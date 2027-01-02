//! Tests for the writable mount, through the [`Inode`] trait the VFS calls.
//!
//! What they check is that the trait's contract holds over a real volume:
//! what a write puts in comes back out of a read, out of a fresh mount after
//! a commit, and out of the stage 11 reader, which knows nothing of this
//! crate; and that a file unlinked while something holds it stays readable
//! until that goes, as POSIX says.

extern crate std;

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::vec;

use ferrix_btrfs::chunk::ChunkMapEntry;
use ferrix_btrfs::volume::{Device, ReadKind, Volume};
use ferrix_sync::SpinParker;
use ferrix_vfs::tmpfs::HeapStorage;
use ferrix_vfs::tmpfs::Storage;
use ferrix_vfs::{Clock, Errno, FileSystem, FileType, Inode, Metadata, NewNode, Timespec};

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use ferrix_btrfs::BtrfsError;

use super::{BLOCK, IMAGE_SIZE};
use crate::rw::RwBtrfs;

/// An empty volume with `mkfs.btrfs`'s defaults, which the write path starts
/// from.
const BLANK: &[u8] = include_bytes!("../../../format/testdata/blank.img.packed");
/// A volume whose default subvolume is not the top-level tree: not writable.
const SUBVOL: &[u8] = include_bytes!("../../../format/testdata/default-subvol.img.packed");

/// A packed image in memory that can be written to, shared by every clone,
/// as one disk is.
#[derive(Clone, Debug)]
struct Disk(Arc<Mutex<BTreeMap<u64, [u8; BLOCK]>>>);

impl Disk {
    fn new(packed: &[u8]) -> Disk {
        let blocks = packed
            .as_chunks::<{ 8 + BLOCK }>()
            .0
            .iter()
            .map(|record| {
                let offset = u64::from_le_bytes(record[..8].try_into().unwrap());
                (offset, record[8..].try_into().unwrap())
            })
            .collect();
        Disk(Arc::new(Mutex::new(blocks)))
    }
}

impl Device for Disk {
    fn read_at(
        &mut self,
        physical: u64,
        buf: &mut [u8],
        _kind: ReadKind,
    ) -> Result<(), BtrfsError> {
        if physical
            .checked_add(buf.len() as u64)
            .is_none_or(|end| end > IMAGE_SIZE)
        {
            return Err(BtrfsError::DeviceRead { physical });
        }
        let blocks = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut done = 0;
        while done < buf.len() {
            let at = physical + done as u64;
            let base = at - at % BLOCK as u64;
            let within = (at - base) as usize;
            let take = (BLOCK - within).min(buf.len() - done);
            match blocks.get(&base) {
                Some(block) => {
                    buf[done..done + take].copy_from_slice(&block[within..within + take]);
                }
                None => buf[done..done + take].fill(0),
            }
            done += take;
        }
        Ok(())
    }
}

impl ferrix_btrfs_write::WriteDevice for Disk {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        if physical
            .checked_add(data.len() as u64)
            .is_none_or(|end| end > IMAGE_SIZE)
        {
            return Err(ferrix_btrfs_write::Error::DeviceWrite { physical });
        }
        let mut blocks = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut done = 0;
        while done < data.len() {
            let at = physical + done as u64;
            let base = at - at % BLOCK as u64;
            let within = (at - base) as usize;
            let take = (BLOCK - within).min(data.len() - done);
            let block = blocks.entry(base).or_insert([0; BLOCK]);
            block[within..within + take].copy_from_slice(&data[done..done + take]);
            done += take;
        }
        Ok(())
    }

    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        Ok(())
    }
}

/// A clock that stands still, so a test's timestamps are its own.
#[derive(Debug)]
struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timespec {
        Timespec {
            tv_sec: 1_790_000_000,
            tv_nsec: 0,
        }
    }
}

/// [`Fixed`]'s time and the milliseconds a test has moved it on by: for
/// the pause between two reloads of a short volume.
#[derive(Debug, Default)]
struct Stepping(std::sync::atomic::AtomicU64);

impl Stepping {
    fn advance_ms(&self, ms: u64) {
        let _ = self.0.fetch_add(ms, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Clock for Stepping {
    fn now(&self) -> Timespec {
        let ms = self.0.load(std::sync::atomic::Ordering::Relaxed);
        Timespec {
            tv_sec: 1_790_000_000 + i64::try_from(ms / 1000).unwrap(),
            tv_nsec: i64::try_from(ms % 1000).unwrap() * 1_000_000,
        }
    }
}

/// A `notice` for a mount whose words no test reads: [`NOTICES`] is every
/// test's, and one counts what stands in it.
const QUIET: fn(core::fmt::Arguments<'_>) = |_| {};

/// What mounts have said through their `notice`.
static NOTICES: Mutex<Vec<std::string::String>> = Mutex::new(Vec::new());

fn notice(what: core::fmt::Arguments<'_>) {
    NOTICES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(std::format!("{what}"));
}

fn storage() -> Arc<dyn Storage> {
    Arc::new(HeapStorage::new(1 << 30))
}

fn mount(disk: &Disk) -> Arc<RwBtrfs<Disk>> {
    RwBtrfs::mount(
        disk.clone(),
        0x0800_0010,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .expect("the blank volume mounts for writing")
}

/// Make a file with `data` in it under `dir`.
fn make_file(dir: &Arc<dyn Inode>, name: &[u8], data: &[u8]) -> Arc<dyn Inode> {
    let file = dir.create(name, NewNode::Regular, 0o644).unwrap();
    if !data.is_empty() {
        assert_eq!(file.write_at(0, data, false).unwrap().0, data.len());
    }
    file
}

/// Read a whole file through the trait.
fn read_all(file: &Arc<dyn Inode>) -> Vec<u8> {
    let size = usize::try_from(file.metadata().size).unwrap();
    let mut out = vec![0u8; size];
    let read = file.read_at(0, &mut out).unwrap();
    out.truncate(read);
    out
}

/// What the stage 11 reader makes of the volume: it knows nothing of the
/// write path, so it is the check that the bytes are really btrfs.
fn read_back_with_the_reader(disk: &Disk, path: &[&[u8]]) -> Option<Metadata> {
    let mut device = disk.clone();
    let mut node = vec![0u8; 65536];
    let volume = Volume::open(&mut device, vec![ChunkMapEntry::EMPTY; 256], &mut node).unwrap();
    let subvolume = volume.default_subvolume();
    let mut ino = subvolume.root_dir();
    for part in path {
        let entry = subvolume
            .lookup(&mut device, ino, part, &mut node)
            .unwrap()?;
        match entry.target {
            ferrix_btrfs::fs::Target::Inode(next) => ino = next,
            ferrix_btrfs::fs::Target::Subvolume(_) => return None,
        }
    }
    let item = subvolume.inode(&mut device, ino, &mut node).unwrap()?;
    crate::metadata(ino, &item, volume.sectorsize()).ok()
}

#[test]
fn a_tree_made_through_the_trait_survives_a_remount() {
    let disk = Disk::new(BLANK);
    let data = vec![7u8; 100_000];
    {
        let fs = mount(&disk);
        let root = fs.root();
        let dir = root.create(b"dir", NewNode::Directory, 0o755).unwrap();
        let file = make_file(&dir, b"file", &data);
        let small = make_file(&root, b"small", b"inline bytes");
        let link = root
            .create(b"link", NewNode::Symlink(b"dir/file"), 0o777)
            .unwrap();
        assert_eq!(link.read_link().unwrap(), b"dir/file");
        assert_eq!(read_all(&file), data);
        assert_eq!(read_all(&small), b"inline bytes");
        file.fsync(false).unwrap();
        fs.sync().unwrap();
    }
    // A fresh mount, from the bytes alone.
    let fs = mount(&disk);
    let dir = fs.root().lookup(b"dir").unwrap();
    let file = dir.lookup(b"file").unwrap();
    assert_eq!(file.metadata().size, data.len() as u64);
    assert_eq!(read_all(&file), data);
    assert_eq!(
        read_all(&fs.root().lookup(b"small").unwrap()),
        b"inline bytes"
    );
    assert_eq!(
        fs.root().lookup(b"link").unwrap().read_link().unwrap(),
        b"dir/file"
    );
    // And the reader agrees about the file.
    let meta = read_back_with_the_reader(&disk, &[b"dir", b"file"]).expect("the reader finds it");
    assert_eq!(meta.size, data.len() as u64);
    assert_eq!(meta.kind, FileType::Regular);
}

#[test]
fn writes_land_where_they_are_asked_to() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let file = make_file(&root, b"file", &vec![1u8; 20_000]);
    // Overwrite the middle, append past the end, and write into a hole.
    let _ = file.write_at(4096, &[2u8; 100], false).unwrap();
    let _ = file.write_at(0, &[3u8; 7], true).unwrap();
    let _ = file.write_at(100_000, &[4u8; 10], false).unwrap();
    let mut expected = vec![1u8; 20_000];
    expected[4096..4196].fill(2);
    expected.extend_from_slice(&[3u8; 7]);
    expected.resize(100_000, 0);
    expected.extend_from_slice(&[4u8; 10]);
    assert_eq!(read_all(&file), expected);
    fs.sync().unwrap();
    let fs = mount(&disk);
    let file = fs.root().lookup(b"file").unwrap();
    assert_eq!(read_all(&file), expected, "after a commit and a remount");
}

/// A store whose "mapping" is the store itself, written as a program writes
/// a shared mapping: directly, with no word to the mount. It says what was
/// written as the kernel's object does, every page it holds.
#[derive(Debug)]
struct MappedStorage(HeapStorage);

#[derive(Debug)]
struct Mapped {
    pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
    /// Pages written through the "mapping", and whether one was made.
    written: Mutex<(BTreeMap<u64, ()>, bool)>,
}

impl Mapped {
    /// Write through the mapping.
    fn write(&self, offset: u64, data: &[u8]) {
        self.pages.write(offset, data).unwrap();
        let mut written = self.written.lock().unwrap();
        let first = offset / 4096;
        let last = (offset + data.len() as u64 - 1) / 4096;
        for page in first..=last {
            let _ = written.0.insert(page, ());
        }
        written.1 = true;
    }
}

/// The store the mount holds: the object is shared with the "mapping".
#[derive(Debug)]
struct MappedPages(Arc<Mapped>);

impl ferrix_vfs::tmpfs::Pages for MappedPages {
    fn read(&self, offset: u64, buf: &mut [u8]) -> ferrix_vfs::Result<()> {
        self.0.pages.read(offset, buf)
    }
    fn write(&self, offset: u64, data: &[u8]) -> ferrix_vfs::Result<()> {
        self.0.pages.write(offset, data)
    }
    fn discard_from(&self, offset: u64) {
        self.0.pages.discard_from(offset);
    }
    fn source_cut(&self) {
        self.0.pages.source_cut();
    }
    fn committed_bytes(&self) -> u64 {
        self.0.pages.committed_bytes()
    }
    fn resize(&self, len: u64) {
        self.0.pages.resize(len);
    }
    fn object(&self) -> Option<Arc<dyn core::any::Any + Send + Sync>> {
        Some(Arc::clone(&self.0) as Arc<dyn core::any::Any + Send + Sync>)
    }
    fn mapped_writes(&self) -> ferrix_vfs::Result<(Vec<u64>, bool)> {
        let mut written = self.0.written.lock().map_err(|_| Errno::EIO)?;
        let pages = if core::mem::take(&mut written.1) {
            written.0.keys().copied().collect()
        } else {
            Vec::new()
        };
        Ok((pages, Arc::strong_count(&self.0) > 1))
    }
}

impl Storage for MappedStorage {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.wrap(self.0.allocate()?)
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.wrap(self.0.allocate_with(source)?)
    }
    fn max_file_size(&self) -> u64 {
        self.0.max_file_size()
    }
}

impl MappedStorage {
    #[expect(clippy::unnecessary_wraps, reason = "the shape `Storage` wants")]
    fn wrap(
        &self,
        pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        Ok(Box::new(MappedPages(Arc::new(Mapped {
            pages,
            written: Mutex::new((BTreeMap::new(), false)),
        }))))
    }
}

#[test]
fn what_a_shared_mapping_writes_is_kept_and_written_back() {
    // A linker writes its output through a shared mapping: the file is made,
    // cut to its length, mapped, written and let go, and nothing tells the
    // mount which pages changed. They must outlive the file's last reference
    // and reach the disk at the next commit.
    let disk = Disk::new(BLANK);
    let fs = RwBtrfs::mount(
        disk.clone(),
        0x0800_0010,
        Arc::new(MappedStorage(HeapStorage::new(1 << 30))),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let file = make_file(&fs.root(), b"linked", b"");
    file.set_len(3 * 4096).unwrap();
    let object = file.mapping().expect("the store is mapped");
    let mapped = object.downcast::<Mapped>().unwrap();
    // A commit between handing the object out and the first write: the
    // kernel counts a mapping in only after `mapping` answers.
    fs.sync().unwrap();
    mapped.write(0, b"\x7fELF");
    mapped.write(2 * 4096 + 10, b"tail");
    drop(mapped);
    drop(file);
    let mut expected = vec![0u8; 3 * 4096];
    expected[..4].copy_from_slice(b"\x7fELF");
    expected[2 * 4096 + 10..2 * 4096 + 14].copy_from_slice(b"tail");
    let file = fs.root().lookup(b"linked").unwrap();
    assert_eq!(read_all(&file), expected, "while the file is closed");
    drop(file);
    fs.sync().unwrap();
    let fs = mount(&disk);
    assert_eq!(
        read_all(&fs.root().lookup(b"linked").unwrap()),
        expected,
        "after a commit and a remount"
    );
}

#[test]
fn a_write_answers_the_offset_just_past_it() {
    // What `write` moves the file's position to, as the trait says. The
    // kernel copies a write in 4 KiB pieces, so an answer of the start put
    // every piece over the first, and every file a program wrote on the
    // volume with `write` was one page long.
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let file = make_file(&fs.root(), b"file", b"");
    assert_eq!(file.write_at(0, &[1u8; 4096], false).unwrap(), (4096, 4096));
    assert_eq!(
        file.write_at(4096, &[2u8; 100], false).unwrap(),
        (100, 4196)
    );
    assert_eq!(file.write_at(0, &[3u8; 10], true).unwrap(), (10, 4206));
    assert_eq!(file.write_at(8, &[4u8; 2], false).unwrap(), (2, 10));
    assert_eq!(file.metadata().size, 4206);
}

#[test]
fn what_is_written_outlives_the_last_reference_to_its_file() {
    // A build closes each object file and opens it again to archive it, and
    // nothing need hold the inode in between: the VFS keeps a bounded number
    // of names. The writes must wait for their writeback rather than go with
    // the inode object, and a commit between two writes must not leave the
    // file as long as it was then. Found by reading, while looking for why
    // `cargo xtask test-selfhost`'s rustc read its object files back short.
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let head = vec![1u8; 10_000];
    let tail = vec![2u8; 30_000];
    let file = make_file(&fs.root(), b"object", &head);
    fs.sync().unwrap();
    let _ = file.write_at(head.len() as u64, &tail, false).unwrap();
    let _ = file.write_at(0, &[3u8; 64], false).unwrap();
    drop(file);
    let mut expected = head;
    expected.extend_from_slice(&tail);
    expected[..64].fill(3);
    let file = fs.root().lookup(b"object").unwrap();
    assert_eq!(file.metadata().size, expected.len() as u64);
    assert_eq!(read_all(&file), expected);
    // One never committed at all, made and let go.
    drop(make_file(&fs.root(), b"fresh", b"not yet on the disk"));
    assert_eq!(
        read_all(&fs.root().lookup(b"fresh").unwrap()),
        b"not yet on the disk"
    );
    // And the writeback they were kept for reaches the disk.
    drop(file);
    fs.sync().unwrap();
    let fs = mount(&disk);
    assert_eq!(read_all(&fs.root().lookup(b"object").unwrap()), expected);
    assert_eq!(
        read_all(&fs.root().lookup(b"fresh").unwrap()),
        b"not yet on the disk"
    );
}

#[test]
fn truncation_cuts_and_extends() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let file = make_file(&fs.root(), b"file", &vec![9u8; 30_000]);
    file.set_len(5000).unwrap();
    assert_eq!(read_all(&file), vec![9u8; 5000]);
    file.set_len(9000).unwrap();
    let mut expected = vec![9u8; 5000];
    expected.resize(9000, 0);
    assert_eq!(read_all(&file), expected, "the gap reads as zeros");
    fs.sync().unwrap();
    let fs = mount(&disk);
    assert_eq!(read_all(&fs.root().lookup(b"file").unwrap()), expected);
}

#[test]
fn a_listing_names_every_entry_once() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let dir = root.create(b"dir", NewNode::Directory, 0o755).unwrap();
    for index in 0..50 {
        let name = std::format!("f{index:02}");
        let _ = make_file(&dir, name.as_bytes(), b"x");
    }
    let _ = dir.create(b"sub", NewNode::Directory, 0o755).unwrap();
    let mut names = Vec::new();
    let mut cursor = 0;
    // In pieces, resuming from the cursor, the way `getdents64` asks.
    loop {
        let mut piece = Vec::new();
        dir.read_dir(cursor, &mut |entry| {
            piece.push((entry.name.to_vec(), entry.kind, entry.next));
            piece.len() < 7
        })
        .unwrap();
        let Some(&(_, _, next)) = piece.last() else {
            break;
        };
        cursor = next;
        names.extend(piece.into_iter().map(|(name, kind, _)| (name, kind)));
    }
    assert_eq!(names.len(), 51);
    assert!(names.contains(&(b"f00".to_vec(), FileType::Regular)));
    assert!(names.contains(&(b"sub".to_vec(), FileType::Directory)));
    let mut sorted: Vec<Vec<u8>> = names.iter().map(|(name, _)| name.clone()).collect();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 51, "no entry is listed twice");
}

#[test]
fn renaming_and_unlinking_move_names_about() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let dir = root.create(b"dir", NewNode::Directory, 0o755).unwrap();
    let file = make_file(&root, b"file", b"contents");
    root.link(b"hard", &file).unwrap();
    assert_eq!(file.metadata().nlink, 2);
    root.rename(b"file", &dir, b"moved", false).unwrap();
    assert_eq!(root.lookup(b"file").unwrap_err(), Errno::ENOENT);
    assert_eq!(read_all(&dir.lookup(b"moved").unwrap()), b"contents");
    root.unlink(b"hard").unwrap();
    assert_eq!(dir.lookup(b"moved").unwrap().metadata().nlink, 1);
    // A directory with something in it will not go, and an empty one will.
    assert_eq!(root.rmdir(b"dir").unwrap_err(), Errno::ENOTEMPTY);
    dir.unlink(b"moved").unwrap();
    root.rmdir(b"dir").unwrap();
    assert_eq!(root.lookup(b"dir").unwrap_err(), Errno::ENOENT);
    fs.sync().unwrap();
    let fs = mount(&disk);
    assert_eq!(fs.root().lookup(b"dir").unwrap_err(), Errno::ENOENT);
}

#[test]
fn a_file_unlinked_while_open_stays_readable() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let file = make_file(&root, b"doomed", b"still here");
    root.unlink(b"doomed").unwrap();
    assert_eq!(root.lookup(b"doomed").unwrap_err(), Errno::ENOENT);
    assert_eq!(file.metadata().nlink, 0);
    assert_eq!(read_all(&file), b"still here", "the open file still reads");
    let ino = file.metadata().ino;
    fs.sync().unwrap();
    drop(file);
    // The next operation drains what the drop left, and the inode goes.
    let _ = root.lookup(b"anything");
    fs.sync().unwrap();
    let fs = mount(&disk);
    assert_eq!(fs.root().lookup(b"doomed").unwrap_err(), Errno::ENOENT);
    assert!(ino >= 256);
}

/// Whether the last commit still has inode `ino`, as the stage 11 reader
/// sees it.
fn committed(disk: &Disk, ino: u64) -> bool {
    let mut device = disk.clone();
    let mut node = vec![0u8; 65536];
    let volume = Volume::open(&mut device, vec![ChunkMapEntry::EMPTY; 256], &mut node).unwrap();
    let found = volume
        .default_subvolume()
        .inode(&mut device, ino, &mut node);
    found.unwrap().is_some()
}

/// The N150 box, 2027-01-01: a state file replaced twice a second left every
/// replaced copy behind, 264,333 of them, and the volume no longer mounted.
///
/// Verifies: L.btrfs.156
#[test]
fn a_file_replaced_by_a_rename_goes_with_its_last_user() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    // Held by nobody: gone with the rename.
    let old = make_file(&root, b"state", b"old").metadata().ino;
    fs.sync().unwrap();
    let _ = make_file(&root, b"state.new", b"new");
    root.rename(b"state.new", &root, b"state", true).unwrap();
    fs.sync().unwrap();
    assert!(!committed(&disk, old), "the replaced file stayed");
    // Not written back yet: the mount holds it until the sync has done that.
    let old = make_file(&root, b"late", b"old").metadata().ino;
    let _ = make_file(&root, b"late.new", b"new");
    root.rename(b"late.new", &root, b"late", true).unwrap();
    fs.sync().unwrap();
    fs.sync().unwrap();
    assert!(!committed(&disk, old), "the unwritten replaced file stayed");
    // Held open: readable, without a name, and gone with its user.
    let open = root.lookup(b"state").unwrap();
    let old = open.metadata().ino;
    let _ = make_file(&root, b"state.new", b"newer");
    root.rename(b"state.new", &root, b"state", true).unwrap();
    assert_eq!(open.metadata().nlink, 0);
    assert_eq!(read_all(&open), b"new");
    fs.sync().unwrap();
    assert!(
        committed(&disk, old),
        "the replaced file went before its user"
    );
    drop(open);
    fs.sync().unwrap();
    assert!(
        !committed(&disk, old),
        "the replaced file outlived its user"
    );
    // One of two names replaced: the file keeps the other.
    let twice = root.lookup(b"state").unwrap();
    root.link(b"second", &twice).unwrap();
    let old = twice.metadata().ino;
    drop(twice);
    let _ = make_file(&root, b"state.new", b"newest");
    root.rename(b"state.new", &root, b"state", true).unwrap();
    fs.sync().unwrap();
    assert!(committed(&disk, old), "a file with a name left went");
    let second = root.lookup(b"second").unwrap();
    assert_eq!(second.metadata().nlink, 1);
    assert_eq!(read_all(&second), b"newer");
    // An empty directory replaced by another goes too.
    let gone = root.create(b"d", NewNode::Directory, 0o755).unwrap();
    let old = gone.metadata().ino;
    drop(gone);
    let _ = root.create(b"e", NewNode::Directory, 0o755).unwrap();
    root.rename(b"e", &root, b"d", true).unwrap();
    fs.sync().unwrap();
    assert!(!committed(&disk, old), "the replaced directory stayed");
}

#[test]
fn a_volume_with_a_subvolume_is_not_writable() {
    let disk = Disk::new(SUBVOL);
    let failed = RwBtrfs::mount(
        disk,
        0x0800_0010,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    );
    assert_eq!(
        failed.err(),
        Some(Errno::EROFS),
        "subvolumes are refused, not damaged"
    );
}

#[test]
fn statfs_says_it_is_btrfs() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let stat = fs.statfs();
    assert_eq!(stat.magic, crate::BTRFS_SUPER_MAGIC);
    assert_eq!(stat.block_size, 4096);
    assert!(stat.blocks_free > 0 && stat.blocks_free <= stat.blocks);
}

/// Verifies: L.btrfs.105
#[test]
fn a_full_volume_answers_enospc_and_stays_usable() {
    // A `dd` into a nearly full /data latched the whole mount into EIO: the
    // writes went into the page cache, and the commit that made them extents
    // ran out half-way and aborted. A write must hear ENOSPC itself, and the
    // volume must go on: what was there reads back, and deleting makes room.
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let keep = make_file(&root, b"keep", &[5u8; 10_000]);
    fs.sync().unwrap();
    let room = fs.statfs().blocks_available * 4096;
    assert_eq!(
        room,
        volume_room(&disk),
        "statfs is the volume's room exactly"
    );
    let big = root.create(b"big", NewNode::Regular, 0o644).unwrap();
    let piece = vec![9u8; 100_000];
    let mut offset = 0u64;
    let error = loop {
        match big.write_at(offset, &piece, false) {
            Ok((n, _)) => offset += n as u64,
            Err(error) => break error,
        }
        assert!(
            offset <= room,
            "wrote {offset} bytes, past the {room} statfs offered"
        );
    };
    assert_eq!(error, Errno::ENOSPC);
    assert_eq!(
        offset, room,
        "a write stopped short of the room statfs offered"
    );
    assert_eq!(fs.statfs().blocks_available, 0);
    // Everything `write` took is kept.
    fs.sync().unwrap();
    assert_eq!(big.metadata().size, offset);
    assert!(read_all(&big).iter().all(|&byte| byte == 9));
    assert_eq!(read_all(&keep), vec![5u8; 10_000]);
    assert_eq!(volume_room(&disk), 0);
    // Deleted, the room comes back at the commit: a write straight after
    // the unlink commits for it rather than answer ENOSPC.
    root.unlink(b"big").unwrap();
    drop(big);
    drop(make_file(&root, b"again", &[3u8; 1 << 20]));
    fs.sync().unwrap();
    assert_eq!(
        fs.statfs().blocks_available * 4096,
        volume_room(&disk),
        "statfs is the volume's room exactly"
    );
    assert_eq!(volume_room(&disk), room - (1 << 20));
    fs.sync().unwrap();
    drop((keep, root, fs));
    let fs = mount(&disk);
    let again = fs.root().lookup(b"again").unwrap();
    assert_eq!(read_all(&again), vec![3u8; 1 << 20]);
    assert!(fs.root().lookup(b"big").is_err());
}

/// What the volume on `disk` can take, as a fresh open of its last commit
/// measures it.
fn volume_room(disk: &Disk) -> u64 {
    ferrix_btrfs_write::WriteVolume::open(disk.clone())
        .unwrap()
        .data_room()
}

/// A disk whose writes, and then reads, can be made to fail.
#[derive(Clone, Debug)]
struct Failing {
    disk: Disk,
    fail: Arc<std::sync::atomic::AtomicBool>,
    fail_reads: Arc<std::sync::atomic::AtomicBool>,
    /// Reads answer that memory ran out, as a device's buffer refused does.
    starve_reads: Arc<std::sync::atomic::AtomicBool>,
}

impl Device for Failing {
    fn read_at(&mut self, physical: u64, buf: &mut [u8], kind: ReadKind) -> Result<(), BtrfsError> {
        if self.fail_reads.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(BtrfsError::DeviceRead { physical });
        }
        if self.starve_reads.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(BtrfsError::OutOfMemory);
        }
        self.disk.read_at(physical, buf, kind)
    }
}

impl ferrix_btrfs_write::WriteDevice for Failing {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        if self.fail.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(ferrix_btrfs_write::Error::DeviceWrite { physical });
        }
        self.disk.write_at(physical, data)
    }

    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        Ok(())
    }
}

/// Verifies: L.btrfs.21, H.STORE.8
#[test]
fn an_aborted_transaction_leaves_the_mount_read_only_at_its_last_commit() {
    let disk = Disk::new(BLANK);
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let device = Failing {
        disk: disk.clone(),
        fail: Arc::clone(&fail),
        fail_reads: Arc::default(),
        starve_reads: Arc::default(),
    };
    let fs = RwBtrfs::mount(
        device,
        0x0800_0011,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    let kept = make_file(&root, b"kept", &[1u8; 50_000]);
    fs.sync().unwrap();
    let lost = make_file(&root, b"lost", &[2u8; 50_000]);
    fail.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(fs.sync(), Err(Errno::EIO), "the commit's write fails");
    fail.store(false, std::sync::atomic::Ordering::Relaxed);
    // From here: reads, at the last commit; no changes.
    assert_eq!(fs.root().lookup(b"kept").map(|_| ()), Ok(()));
    assert_eq!(read_all(&kept), vec![1u8; 50_000]);
    assert!(
        fs.root().lookup(b"lost").is_err(),
        "the aborted transaction is gone"
    );
    assert_eq!(lost.write_at(0, b"more", false).err(), Some(Errno::EROFS));
    // A truncation is refused before it cuts what the cache holds.
    assert_eq!(kept.set_len(0).err(), Some(Errno::EROFS));
    assert_eq!(read_all(&kept), vec![1u8; 50_000]);
    assert_eq!(
        root.create(b"new", NewNode::Regular, 0o644).err(),
        Some(Errno::EROFS)
    );
    assert_eq!(fs.statfs().blocks_available, 0);
    assert_eq!(fs.sync(), Ok(()));
    let said = NOTICES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert!(
        said.iter()
            .any(|line| line.contains("device write") && line.contains("read-only")),
        "the mount said why: {said:?}"
    );
    // And the disk holds that last commit.
    drop((kept, lost, root, fs));
    let fs = mount(&disk);
    assert!(fs.root().lookup(b"kept").is_ok());
    assert!(fs.root().lookup(b"lost").is_err());
}

/// A disk that refuses its next so many writes.
#[derive(Clone, Debug)]
struct BadWrites(Disk, Arc<std::sync::atomic::AtomicU32>);

impl BadWrites {
    fn mounted() -> (
        Disk,
        Arc<std::sync::atomic::AtomicU32>,
        Arc<RwBtrfs<BadWrites>>,
    ) {
        let disk = Disk::new(BLANK);
        let refuse = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let device = BadWrites(disk.clone(), Arc::clone(&refuse));
        let fs = RwBtrfs::mount(
            device,
            0x0800_0011,
            storage(),
            Arc::new(Fixed),
            &SpinParker,
            notice,
        )
        .unwrap();
        (disk, refuse, fs)
    }
}

impl Device for BadWrites {
    fn read_at(&mut self, physical: u64, buf: &mut [u8], kind: ReadKind) -> Result<(), BtrfsError> {
        self.0.read_at(physical, buf, kind)
    }
}

impl ferrix_btrfs_write::WriteDevice for BadWrites {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        use std::sync::atomic::Ordering::SeqCst;
        if self
            .1
            .try_update(SeqCst, SeqCst, |left| left.checked_sub(1))
            .is_ok()
        {
            return Err(ferrix_btrfs_write::Error::DeviceWrite { physical });
        }
        self.0.write_at(physical, data)
    }

    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        Ok(())
    }
}

/// Verifies: L.btrfs.148
#[test]
fn a_refused_write_of_one_files_data_fails_that_fsync_and_nothing_else() {
    use std::sync::atomic::Ordering::SeqCst;
    let (disk, refuse, fs) = BadWrites::mounted();
    let root = fs.root();
    let file = make_file(&root, b"file", &[1u8; 50_000]);
    fs.sync().unwrap();
    let _ = file.write_at(4096, &[2u8; 8192], false).unwrap();
    // The first write of the writeback is the data.
    refuse.store(1, SeqCst);
    assert_eq!(file.fsync(false), Err(Errno::EIO));
    // The mount goes on, and the pages are written elsewhere.
    let other = make_file(&root, b"other", &[3u8; 9000]);
    other.fsync(false).unwrap();
    file.fsync(false).unwrap();
    let mut want = vec![1u8; 50_000];
    want[4096..12_288].fill(2);
    assert_eq!(read_all(&file), want);
    // And so does a sync that meets one: it commits the rest.
    let _ = file.write_at(0, &[4u8; 4096], false).unwrap();
    want[..4096].fill(4);
    let _ = other.write_at(0, &[5u8; 9000], false).unwrap();
    refuse.store(1, SeqCst);
    assert_eq!(fs.sync(), Err(Errno::EIO));
    fs.sync().unwrap();
    // A crash now, and everything is there.
    let after = mount(&disk);
    assert_eq!(read_all(&after.root().lookup(b"file").unwrap()), want);
    assert_eq!(
        read_all(&after.root().lookup(b"other").unwrap()),
        vec![5u8; 9000]
    );
}

/// After a cut of `file` to 5,000 bytes was refused: it is whole, live, and
/// after a write past the refused cut, an `fsync` and a remount of `disk`.
/// `end` is how the refusal is ended.
fn assert_uncut(file: &Arc<dyn Inode>, mut want: Vec<u8>, disk: &Disk, end: impl FnOnce()) {
    assert_eq!(file.metadata().size, want.len() as u64);
    assert!(read_all(file) == want, "the refused cut shows");
    end();
    assert!(read_all(file) == want, "the refused cut shows later");
    let _ = file.write_at(6000, b"ten bytes!", false).unwrap();
    want[6000..6010].copy_from_slice(b"ten bytes!");
    file.fsync(false).unwrap();
    assert!(read_all(file) == want);
    let after = mount(disk);
    let there = read_all(&after.root().lookup(b"file").unwrap());
    assert!(there == want, "the refused cut reached the disk");
}

/// Verifies: L.btrfs.148
#[test]
fn a_cut_refused_by_the_disk_leaves_the_file_and_the_cache() {
    use std::sync::atomic::Ordering::SeqCst;
    let (disk, refuse, fs) = BadWrites::mounted();
    let root = fs.root();
    let file = make_file(&root, b"file", &[1u8; 50_000]);
    fs.sync().unwrap();
    // Bytes not yet written back, on both sides of the cut: the refused
    // truncation loses neither.
    let mut want = vec![1u8; 50_000];
    for at in [100usize, 30_000] {
        let _ = file.write_at(at as u64, b"dirty", false).unwrap();
        want[at..at + 5].copy_from_slice(b"dirty");
    }
    refuse.store(u32::MAX, SeqCst);
    assert_eq!(file.set_len(5000), Err(Errno::EIO));
    // Again with nothing to write back below the cut: the cut's own sector.
    refuse.store(0, SeqCst);
    file.fsync(false).unwrap();
    let _ = file.write_at(40_000, b"dirty", false).unwrap();
    want[40_000..40_005].copy_from_slice(b"dirty");
    let room = fs.statfs().blocks_available;
    refuse.store(1, SeqCst);
    assert_eq!(file.set_len(5000), Err(Errno::EIO));
    // The page past the cut is dirty yet, and its room still taken.
    assert_eq!(fs.statfs().blocks_available, room);
    assert_uncut(&file, want, &disk, || refuse.store(0, SeqCst));
    file.set_len(5000).unwrap();
    assert_eq!(read_all(&file).len(), 5000);
}

/// Verifies: L.btrfs.151
#[test]
fn a_cut_refused_for_want_of_room_leaves_the_file_and_the_cache() {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let file = make_file(&root, b"file", &[1u8; 50_000]);
    fs.sync().unwrap();
    let room = usize::try_from(fs.statfs().blocks_available * 4096).unwrap();
    let big = root.create(b"big", NewNode::Regular, 0o644).unwrap();
    let piece = vec![9u8; 1 << 20];
    let mut at = 0;
    while at < room {
        let len = piece.len().min(room - at);
        let _ = big.write_at(at as u64, &piece[..len], false).unwrap();
        at += len;
    }
    fs.sync().unwrap();
    assert_eq!(fs.statfs().blocks_available, 0);
    assert_eq!(file.set_len(5000), Err(Errno::ENOSPC));
    // A cut between sectors writes nothing, and makes the room.
    assert_uncut(&file, vec![1u8; 50_000], &disk, || {
        big.set_len(1 << 20).unwrap();
        fs.sync().unwrap();
    });
}

/// Verifies: L.btrfs.151
#[test]
fn a_cut_refused_for_want_of_memory_leaves_the_file_and_the_cache() {
    use core::sync::atomic::Ordering::Relaxed;
    let disk = Disk::new(BLANK);
    let refuse = Arc::new(core::sync::atomic::AtomicBool::new(false));
    let fs = RwBtrfs::mount_reserved(
        disk.clone(),
        0x0800_0014,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
        Some(Box::new(Refusing(Arc::clone(&refuse)))),
    )
    .unwrap();
    let root = fs.root();
    let file = make_file(&root, b"file", &[1u8; 50_000]);
    fs.sync().unwrap();
    refuse.store(true, Relaxed);
    assert_eq!(file.set_len(5000), Err(Errno::ENOMEM));
    assert_uncut(&file, vec![1u8; 50_000], &disk, || {
        refuse.store(false, Relaxed);
    });
}

/// Verifies: L.btrfs.21
#[test]
fn names_of_a_lost_transaction_are_gone_and_the_rest_answer_erofs() {
    use ferrix_vfs::tmpfs::Tmpfs;
    let (_, refuse, fs) = BadWrites::mounted();
    let ns = ferrix_vfs::Namespace::new(
        Tmpfs::for_kernel(1, Arc::new(Fixed), storage(), 0o755),
        Arc::new(SpinParker),
    );
    let ctx = ns.context();
    ns.mkdir(&ctx, None, b"/mnt", 0o755).unwrap();
    let at = ns.resolve(&ctx, None, b"/mnt", true).unwrap();
    let _ = ns
        .mount(Arc::clone(&fs) as Arc<dyn FileSystem>, &at)
        .unwrap();
    let mode = ferrix_vfs::RenameMode::Replace;
    for dir in [b"/mnt/dir".as_slice(), b"/mnt/dir/deep", b"/mnt/empty"] {
        ns.mkdir(&ctx, None, dir, 0o755).unwrap();
    }
    let root = fs.root();
    drop(make_file(&root, b"kept", b"kept"));
    drop(make_file(&root, b"old", b"moved"));
    drop(make_file(&root, b"deleted", b"back again"));
    fs.sync().unwrap();
    // The transaction that will be lost: a rename, a removal, a file and
    // directories made. And a mount below each kind of directory.
    ns.rename(&ctx, (None, b"/mnt/old"), (None, b"/mnt/new"), mode)
        .unwrap();
    ns.unlink(&ctx, None, b"/mnt/deleted").unwrap();
    let _ = ns.resolve(&ctx, None, b"/mnt/deleted", true).err();
    ns.mkdir(&ctx, None, b"/mnt/lost", 0o755).unwrap();
    ns.mkdir(&ctx, None, b"/mnt/made", 0o755).unwrap();
    ns.mkdir(&ctx, None, b"/mnt/made/below", 0o755).unwrap();
    for (dev, on) in [(2, b"/mnt/dir/deep".as_slice()), (3, b"/mnt/made/below")] {
        let at = ns.resolve(&ctx, None, on, true).unwrap();
        let over = Tmpfs::for_kernel(dev, Arc::new(Fixed), storage(), 0o755);
        let _ = ns.mount(over, &at).unwrap();
    }
    refuse.store(u32::MAX, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(fs.sync(), Err(Errno::EIO));
    refuse.store(0, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(fs.root().lookup(b"kept").map(drop), Ok(()));

    // Only the lost transaction had these: not there, by any call.
    for gone in [b"/mnt/new".as_slice(), b"/mnt/lost"] {
        let found = ns.resolve(&ctx, None, gone, true).err();
        assert_eq!(found, Some(Errno::ENOENT), "{gone:?}");
    }
    assert_eq!(
        ns.unlink(&ctx, None, b"/mnt/new").err(),
        Some(Errno::ENOENT)
    );
    // What the last commit has is back, and cannot be changed.
    for back in [b"/mnt/old".as_slice(), b"/mnt/deleted", b"/mnt/kept"] {
        let _ = ns.resolve(&ctx, None, back, true).unwrap();
        assert_eq!(
            ns.unlink(&ctx, None, back).err(),
            Some(Errno::EROFS),
            "{back:?}"
        );
    }
    assert_eq!(
        ns.rmdir(&ctx, None, b"/mnt/empty").err(),
        Some(Errno::EROFS)
    );
    assert_eq!(
        ns.rename(&ctx, (None, b"/mnt/kept"), (None, b"/mnt/x"), mode)
            .err(),
        Some(Errno::EROFS)
    );
    // A name asked of the mount itself, which the volume no longer has.
    assert_eq!(root.unlink(b"new").err(), Some(Errno::EROFS));
    // The mounts are still where they were.
    for on in [b"/mnt/dir/deep".as_slice(), b"/mnt/made/below"] {
        ns.mkdir(&ctx, None, &[on, b"/in"].concat(), 0o755)
            .unwrap_or_else(|error| panic!("the mount on {on:?} is gone: {error:?}"));
    }
}

/// Verifies: L.btrfs.107
#[test]
fn an_aborted_volume_whose_last_commit_cannot_be_read_says_so_once() {
    let disk = Disk::new(BLANK);
    let (fail, fail_reads) = (Arc::default(), Arc::default());
    let device = Failing {
        disk,
        fail: Arc::clone(&fail),
        fail_reads: Arc::clone(&fail_reads),
        starve_reads: Arc::default(),
    };
    let fs = RwBtrfs::mount(
        device,
        0x0800_0012,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    drop(make_file(&root, b"lost", &[2u8; 50_000]));
    let said = |what: &str| {
        NOTICES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|line| line.contains(what))
            .count()
    };
    fail.store(true, std::sync::atomic::Ordering::Relaxed);
    fail_reads.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(fs.sync(), Err(Errno::EIO));
    for _ in 0..3 {
        assert_eq!(root.lookup(b"lost").err(), Some(Errno::EIO));
    }
    assert_eq!(
        said("cannot be read again"),
        1,
        "said once, not at every use"
    );
}

/// Verifies: L.btrfs.123
#[test]
fn a_reload_out_of_memory_is_tried_again_and_the_last_commit_reads_after() {
    let disk = Disk::new(BLANK);
    let (fail, starve) = (Arc::default(), Arc::default());
    let clock = Arc::new(Stepping::default());
    let device = Failing {
        disk,
        fail: Arc::clone(&fail),
        fail_reads: Arc::default(),
        starve_reads: Arc::clone(&starve),
    };
    let fs = RwBtrfs::mount(
        device,
        0x0800_0013,
        storage(),
        Arc::clone(&clock) as Arc<dyn Clock>,
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    let kept = make_file(&root, b"kept-short", &[6u8; 50_000]);
    drop(make_file(&root, b"cold-short", &[8u8; 50_000]));
    fs.sync().unwrap();
    // Looked up again after its object went, and never read: none of its
    // pages is in the cache, so a read of it has to go to the volume.
    let cold = root.lookup(b"cold-short").unwrap();
    let lost = make_file(&root, b"lost-short", &[7u8; 50_000]);
    let said = |what: &str| {
        NOTICES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|line| line.contains(what))
            .count()
    };
    // The commit's write fails, which aborts; the reload then finds no
    // memory to read the last commit with.
    fail.store(true, std::sync::atomic::Ordering::Relaxed);
    starve.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(fs.sync(), Err(Errno::EIO));
    fail.store(false, std::sync::atomic::Ordering::Relaxed);
    // Short of memory, not of the disk: every answer is ENOMEM, which a
    // page-in retries, never EIO, which is a SIGBUS (W3).
    for _ in 0..3 {
        assert_eq!(root.lookup(b"kept-short").err(), Some(Errno::ENOMEM));
    }
    let mut page = vec![0u8; 4096];
    assert_eq!(cold.read_at(0, &mut page).err(), Some(Errno::ENOMEM));
    assert_eq!(
        root.create(b"new-short", NewNode::Regular, 0o644).err(),
        Some(Errno::ENOMEM)
    );
    // What was written before the abort is lost: an answer about it stays
    // EIO, never an ENOMEM that says to try again (W3.1).
    assert_eq!(lost.fsync(false).err(), Some(Errno::EIO));
    assert_eq!(fs.sync().err(), Some(Errno::EIO));
    assert_eq!(said("could not be read again yet"), 1, "said once");
    assert_eq!(said("every answer ENOMEM (EIO for writes made before"), 1);
    // Memory back, but within a quarter of a second of the last reload:
    // none is tried, and the answer is still ENOMEM, at once.
    starve.store(false, std::sync::atomic::Ordering::Relaxed);
    clock.advance_ms(249);
    assert_eq!(root.lookup(b"kept-short").err(), Some(Errno::ENOMEM));
    // Past it: the next use reads the last commit, and so does every one
    // after it.
    clock.advance_ms(1);
    assert_eq!(root.lookup(b"kept-short").map(|_| ()), Ok(()));
    assert!(
        root.lookup(b"lost-short").is_err(),
        "the aborted transaction"
    );
    assert_eq!(read_all(&kept), vec![6u8; 50_000]);
    assert_eq!(read_all(&cold), vec![8u8; 50_000]);
    assert_eq!(
        root.create(b"new-short", NewNode::Regular, 0o644).err(),
        Some(Errno::EROFS)
    );
    assert_eq!(said("read again once memory came back"), 1);
}

/// Verifies: L.btrfs.106
#[test]
fn creates_on_full_trees_answer_enospc_and_the_mount_stays_writable() {
    // 22,738 creates on this fixture used to end in an aborted transaction
    // and a read-only mount, losing everything since the last commit.
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    let name = |n: u32| std::format!("f{n:0>200}");
    let mut made = 0u32;
    let error = loop {
        match root.create(name(made).as_bytes(), NewNode::Regular, 0o644) {
            Ok(_) => made += 1,
            Err(error) => break error,
        }
        assert!(made < 200_000, "the trees never filled");
    };
    assert_eq!(error, Errno::ENOSPC, "a create on full trees");
    assert_eq!(
        root.create(b"one-more", NewNode::Regular, 0o644).err(),
        Some(Errno::ENOSPC),
        "the mount stays writable"
    );
    fs.sync().expect("the commit's room was kept back");
    for n in 0..64 {
        root.unlink(name(n).as_bytes())
            .expect("a deletion on full trees");
    }
    fs.sync().unwrap();
    drop(
        root.create(b"again", NewNode::Regular, 0o644)
            .expect("room a deletion made"),
    );
    fs.sync().unwrap();
    drop((root, fs));
    let fs = mount(&disk);
    assert!(fs.root().lookup(b"again").is_ok());
    assert!(fs.root().lookup(name(made - 1).as_bytes()).is_ok());
    assert!(fs.root().lookup(name(0).as_bytes()).is_err());
}

#[test]
fn a_writeback_the_volume_has_no_room_for_keeps_its_pages() {
    // Pages a shared mapping wrote took no room at the write, so the
    // writeback is where the volume turns out full: the file that does not
    // fit keeps its pages dirty, the rest is committed, the mount stays
    // writable, and once room is made the pages reach the disk.
    let disk = Disk::new(BLANK);
    let fs = RwBtrfs::mount(
        disk.clone(),
        0x0800_0013,
        Arc::new(MappedStorage(HeapStorage::new(1 << 30))),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    let room = fs.statfs().blocks_available * 4096;
    let filler = make_file(
        &root,
        b"filler",
        &vec![1u8; usize::try_from(room - (1 << 20)).unwrap()],
    );
    let mapped_len = 4u64 << 20;
    let file = make_file(&root, b"mapped", b"");
    file.set_len(mapped_len).unwrap();
    let mapped = file.mapping().unwrap().downcast::<Mapped>().unwrap();
    for page in 0..mapped_len / 4096 {
        mapped.write(page * 4096, &[7u8; 4096]);
    }
    drop(mapped);
    assert_eq!(
        fs.sync(),
        Err(Errno::ENOSPC),
        "the mapped file does not fit"
    );
    assert_eq!(volume_room(&disk), 0, "what fit was committed");
    drop(
        root.create(b"writable", NewNode::Regular, 0o644)
            .expect("the mount stays writable"),
    );
    drop(filler);
    root.unlink(b"filler").unwrap();
    fs.sync().expect("room for the kept pages");
    drop((file, root, fs));
    let fs = mount(&disk);
    let file = fs.root().lookup(b"mapped").unwrap();
    assert_eq!(
        read_all(&file),
        vec![7u8; usize::try_from(mapped_len).unwrap()]
    );
}

/// A disk that runs out of memory on every read and write while `starved`
/// is set, as one reading and writing through buffers it allocates does.
#[derive(Clone, Debug)]
struct Starved {
    disk: Disk,
    starved: Arc<std::sync::atomic::AtomicBool>,
}

impl Starved {
    fn starve(&self, on: bool) {
        self.starved.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    fn is_starved(&self) -> bool {
        self.starved.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Device for Starved {
    fn read_at(&mut self, physical: u64, buf: &mut [u8], kind: ReadKind) -> Result<(), BtrfsError> {
        if self.is_starved() {
            return Err(BtrfsError::OutOfMemory);
        }
        self.disk.read_at(physical, buf, kind)
    }
}

impl ferrix_btrfs_write::WriteDevice for Starved {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        if self.is_starved() {
            return Err(ferrix_btrfs_write::Error::OutOfMemory);
        }
        self.disk.write_at(physical, data)
    }

    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        Ok(())
    }
}

#[test]
fn memory_running_out_is_enomem_and_the_mount_keeps_its_last_commit() {
    let disk = Disk::new(BLANK);
    let device = Starved {
        disk: disk.clone(),
        starved: Arc::default(),
    };
    let clock = Arc::new(Stepping::default());
    let fs = RwBtrfs::mount(
        device.clone(),
        0x0800_0013,
        storage(),
        Arc::clone(&clock) as Arc<dyn Clock>,
        &SpinParker,
        QUIET,
    )
    .unwrap();
    let root = fs.root();
    let kept = make_file(&root, b"kept", &[1u8; 50_000]);
    fs.sync().unwrap();
    drop(make_file(&root, b"lost", &[2u8; 50_000]));
    // The commit cannot write for memory: ENOMEM, not EIO, and the
    // transaction is gone as after any failed commit.
    device.starve(true);
    assert_eq!(fs.sync(), Err(Errno::ENOMEM));
    device.starve(false);
    assert_eq!(read_all(&kept), vec![1u8; 50_000]);
    // The commit reloaded the volume as it let it go, and ran out as well: the
    // next use past the pause does it.
    assert_eq!(fs.root().lookup(b"kept").err(), Some(Errno::ENOMEM));
    clock.advance_ms(250);
    assert!(fs.root().lookup(b"kept").is_ok());
    assert_eq!(fs.root().lookup(b"lost").err(), Some(Errno::ENOENT));
    drop((kept, root, fs));
    let fs = mount(&disk);
    assert!(fs.root().lookup(b"kept").is_ok());
    assert!(fs.root().lookup(b"lost").is_err());
}

/// A storage that keeps every source it is handed, so a test can ask a
/// file's source what the kernel's reclaim asks it.
#[derive(Debug)]
struct Sources(
    HeapStorage,
    Mutex<Vec<Arc<dyn ferrix_vfs::tmpfs::PageSource>>>,
);

impl Storage for Sources {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.0.allocate()
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.1
            .lock()
            .map_err(|_| Errno::EIO)?
            .push(Arc::clone(&source));
        self.0.allocate_with(source)
    }
    fn max_file_size(&self) -> u64 {
        self.0.max_file_size()
    }
}

/// Mount `disk` over a [`Sources`].
fn mount_keeping_sources(disk: &Disk) -> (Arc<RwBtrfs<Disk>>, Arc<Sources>) {
    let sources = Arc::new(Sources(HeapStorage::new(1 << 30), Mutex::new(Vec::new())));
    let fs = RwBtrfs::mount(
        disk.clone(),
        0x0800_0010,
        Arc::clone(&sources) as Arc<dyn Storage>,
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .expect("the blank volume mounts for writing");
    (fs, sources)
}

/// What reclaim would be handed of pages 0 to 2, and what it gave back.
fn handed(source: &Arc<dyn ferrix_vfs::tmpfs::PageSource>) -> (Vec<u64>, u64) {
    let mut seen = Vec::new();
    let mut pages = vec![0, 1, 2];
    let stolen = source.reclaim_clean(&mut pages, &mut |clean| {
        seen.extend_from_slice(clean);
        clean.len() as u64
    });
    (seen, stolen)
}

#[test]
fn reclaim_is_handed_only_pages_written_back_and_not_written_since() {
    let disk = Disk::new(BLANK);
    let (fs, sources) = mount_keeping_sources(&disk);
    let file = make_file(&fs.root(), b"f", &[3u8; 3 * 4096]);
    let source = sources.1.lock().unwrap().last().cloned().unwrap();
    assert!(source.reclaimable());
    // Written and not written back: reclaim gets none of them.
    assert_eq!(source.dirty_pages(), 3);
    assert_eq!(handed(&source), (Vec::new(), 0));
    fs.sync().unwrap();
    // Written back: every one.
    assert_eq!(source.dirty_pages(), 0);
    assert_eq!(handed(&source), (vec![0, 1, 2], 3));
    // The middle page written again: the other two.
    let _ = file.write_at(4096, &[9u8; 10], false).unwrap();
    assert_eq!(source.dirty_pages(), 1);
    assert_eq!(handed(&source), (vec![0, 2], 2));
    fs.sync().unwrap();
    assert_eq!(handed(&source), (vec![0, 1, 2], 3));
}

#[test]
fn a_write_waits_until_a_reclaim_of_its_file_is_done() {
    use core::sync::atomic::{AtomicBool, Ordering};
    let disk = Disk::new(BLANK);
    let (fs, sources) = mount_keeping_sources(&disk);
    let file = make_file(&fs.root(), b"f", &[3u8; 3 * 4096]);
    let source = sources.1.lock().unwrap().last().cloned().unwrap();
    fs.sync().unwrap();
    let written = Arc::new(AtomicBool::new(false));
    let mut writer = None;
    let mut pages = vec![0, 1, 2];
    let stolen = source.reclaim_clean(&mut pages, &mut |clean| {
        let (target, flag) = (Arc::clone(&file), Arc::clone(&written));
        writer = Some(std::thread::spawn(move || {
            let _ = target.write_at(0, b"x", false).unwrap();
            flag.store(true, Ordering::SeqCst);
        }));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !written.load(Ordering::SeqCst),
            "a write copied into the file while reclaim gave its pages back"
        );
        clean.len() as u64
    });
    assert_eq!(stolen, 3);
    writer.unwrap().join().unwrap();
    assert!(written.load(Ordering::SeqCst));
    assert_eq!(read_all(&file)[..2], *b"x\x03");
}

#[test]
fn a_commit_written_back_in_slices_reads_back_whole() {
    // More than a few slices of WRITEBACK_PAGES, and a tail of part of one.
    let disk = Disk::new(BLANK);
    let data: Vec<u8> = (0..5 * 1024 * 1024 + 1000)
        .map(|i: u32| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let (fs, sources) = mount_keeping_sources(&disk);
    let file = make_file(&fs.root(), b"big", &data);
    let source = sources.1.lock().unwrap().last().cloned().unwrap();
    assert_eq!(source.dirty_pages(), data.len().div_ceil(4096) as u64);
    fs.sync().unwrap();
    assert_eq!(source.dirty_pages(), 0);
    assert_eq!(read_all(&file), data);
    drop((file, source, sources, fs));
    let fs = mount(&disk);
    let file = fs.root().lookup(b"big").unwrap();
    assert_eq!(read_all(&file), data);
    let meta = read_back_with_the_reader(&disk, &[b"big"]).unwrap();
    assert_eq!(meta.size, data.len() as u64);
}

/// A writable file's dentry kept for its cached pages goes out of the kept
/// set when the file is unlinked, and the file -- inode and pages -- goes
/// when its last user lets go, not when reclaim gets round to it: a file
/// with no name is never kept (`holds_cached_pages`, nlink > 0; the
/// consultant, ledger line 2336 (6)).
#[test]
fn an_unlinked_kept_file_goes_with_its_last_user() {
    use ferrix_vfs::{Namespace, OpenFlags};
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let ns = Namespace::with_cache(
        Arc::clone(&fs) as Arc<dyn FileSystem>,
        4,
        Arc::new(SpinParker),
    );
    let ctx = ns.context();
    let create = OpenFlags {
        read: true,
        write: true,
        create: true,
        ..OpenFlags::default()
    };
    let file = ns.open(&ctx, None, b"/kept", &create, 0o644).unwrap();
    assert_eq!(file.write(&[5u8; 3 * 4096]).unwrap(), 3 * 4096);
    drop(file);
    // Written back: the mount holds a file with dirty pages until then.
    fs.sync().unwrap();
    for i in 0..16 {
        let _ = ns.resolve(&ctx, None, std::format!("/miss-{i}").as_bytes(), true);
    }
    assert_eq!(
        ns.kept_for_pages(),
        1,
        "the written file's dentry was not kept"
    );
    let reading = OpenFlags {
        read: true,
        ..OpenFlags::default()
    };
    let open = ns.open(&ctx, None, b"/kept", &reading, 0).unwrap();
    let inode = Arc::downgrade(
        &ns.resolve(&ctx, None, b"/kept", true)
            .unwrap()
            .inode()
            .unwrap(),
    );
    ns.unlink(&ctx, None, b"/kept").unwrap();
    assert_eq!(
        ns.kept_for_pages(),
        0,
        "the unlinked file's dentry stayed kept"
    );
    assert!(
        inode.upgrade().is_some(),
        "the open file went before its user"
    );
    drop(open);
    assert!(
        inode.upgrade().is_none(),
        "the unlinked file outlived its last user"
    );
}

/// The disk as it stands, as a machine whose power went now would leave it:
/// a copy of every block, which nothing written later reaches.
fn power_cut(disk: &Disk) -> Disk {
    let blocks = disk
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    Disk(Arc::new(Mutex::new(blocks)))
}

/// The volume a power cut at this moment leaves, mounted: what a crash after
/// a rename over `target` finds there.
fn target_after_a_cut(disk: &Disk) -> Vec<u8> {
    let fs = mount(&power_cut(disk));
    read_all(&fs.root().lookup(b"target").unwrap())
}

/// `target` holding `old`, committed, and `target.tmp` written with `new`
/// and renamed over it, never synced: what `mv -f` of a fresh copy does.
fn replaced_without_fsync(old: &[u8], new: &[u8]) -> (Disk, Arc<RwBtrfs<Disk>>) {
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let root = fs.root();
    drop(make_file(&root, b"target", old));
    fs.sync().unwrap();
    drop(make_file(&root, b"target.tmp", new));
    root.rename(b"target.tmp", &root, b"target", true).unwrap();
    (disk, fs)
}

#[test]
fn a_file_renamed_over_another_is_committed_with_its_bytes() {
    // An `fsync` of another file after the rename commits the tree's shape,
    // and with it the rename; the renamed file was never synced. The power
    // cut must find the new file whole, never the name on an empty file
    // (N150 box, 2026-10-25: Wine's ntdll.so at 0 bytes).
    let old = vec![b'o'; 40_000];
    let new = vec![b'n'; 60_000];
    let (disk, fs) = replaced_without_fsync(&old, &new);
    let other = make_file(&fs.root(), b"journal", b"a line");
    other.fsync(false).unwrap();
    let found = target_after_a_cut(&disk);
    assert!(
        found == new,
        "after the commit an fsync made, target is {} bytes, not the new {}",
        found.len(),
        new.len()
    );
}

#[test]
fn a_rename_over_a_file_not_yet_committed_leaves_the_old_file() {
    // No commit after the rename: the cut finds the old file whole.
    let old = vec![b'o'; 40_000];
    let new = vec![b'n'; 60_000];
    let (disk, _fs) = replaced_without_fsync(&old, &new);
    assert_eq!(target_after_a_cut(&disk), old);
}

#[test]
fn a_file_renamed_over_another_is_whole_after_a_sync_and_reads_back_meanwhile() {
    // Written back at the rename, the file still reads its bytes before the
    // commit, and a write after the rename is kept as well.
    let old = vec![b'o'; 40_000];
    let new = vec![b'n'; 60_000];
    let (disk, fs) = replaced_without_fsync(&old, &new);
    let target = fs.root().lookup(b"target").unwrap();
    assert_eq!(read_all(&target), new);
    assert_eq!(target.write_at(60_000, b"tail", false).unwrap().0, 4);
    fs.sync().unwrap();
    let mut want = new;
    want.extend_from_slice(b"tail");
    assert_eq!(target_after_a_cut(&disk), want);
}

/// A store whose next allocation makes pages that refuse to be read while
/// [`Poisoning::failing`] is set: one file whose writeback fails with
/// `ENOMEM`, as a copy refused memory would.
#[derive(Debug)]
struct Poisoning {
    heap: HeapStorage,
    next: std::sync::atomic::AtomicBool,
    failing: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for Poisoning {
    fn default() -> Poisoning {
        Poisoning {
            heap: HeapStorage::new(1 << 30),
            next: std::sync::atomic::AtomicBool::new(false),
            failing: Arc::default(),
        }
    }
}

#[derive(Debug)]
struct PoisonedPages {
    pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
    failing: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl ferrix_vfs::tmpfs::Pages for PoisonedPages {
    fn read(&self, offset: u64, buf: &mut [u8]) -> ferrix_vfs::Result<()> {
        if self
            .failing
            .as_ref()
            .is_some_and(|failing| failing.load(std::sync::atomic::Ordering::SeqCst))
        {
            return Err(Errno::ENOMEM);
        }
        self.pages.read(offset, buf)
    }
    fn write(&self, offset: u64, data: &[u8]) -> ferrix_vfs::Result<()> {
        self.pages.write(offset, data)
    }
    fn discard_from(&self, offset: u64) {
        self.pages.discard_from(offset);
    }
    fn source_cut(&self) {
        self.pages.source_cut();
    }
    fn committed_bytes(&self) -> u64 {
        self.pages.committed_bytes()
    }
    fn resize(&self, len: u64) {
        self.pages.resize(len);
    }
}

impl Storage for Poisoning {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        let pages = self.heap.allocate()?;
        Ok(self.wrap(pages))
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        let pages = self.heap.allocate_with(source)?;
        Ok(self.wrap(pages))
    }
    fn max_file_size(&self) -> u64 {
        self.heap.max_file_size()
    }
}

impl Poisoning {
    fn wrap(&self, pages: Box<dyn ferrix_vfs::tmpfs::Pages>) -> Box<dyn ferrix_vfs::tmpfs::Pages> {
        let poisoned = self.next.swap(false, std::sync::atomic::Ordering::SeqCst);
        Box::new(PoisonedPages {
            pages,
            failing: poisoned.then(|| Arc::clone(&self.failing)),
        })
    }
}

#[test]
fn a_file_whose_writeback_fails_holds_back_no_other_files_commit() {
    // One file's writeback refused memory every time used to end the sync
    // before its commit, so the periodic commit never committed again.
    let disk = Disk::new(BLANK);
    let storage = Arc::new(Poisoning::default());
    let fs = RwBtrfs::mount(
        disk.clone(),
        0x0800_0014,
        Arc::clone(&storage) as Arc<dyn Storage>,
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    // The failing file first, so it is met first, as by inode number.
    storage
        .next
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let stuck = make_file(&root, b"stuck", &[3u8; 30_000]);
    let kept = make_file(&root, b"kept", &[4u8; 50_000]);
    storage
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(fs.sync(), Err(Errno::ENOMEM), "the first error is answered");
    let after = mount(&power_cut(&disk));
    assert_eq!(
        read_all(&after.root().lookup(b"kept").unwrap()),
        vec![4u8; 50_000],
        "the other file was committed"
    );
    // The failing file's pages stayed dirty, and go at the next sync.
    storage
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    fs.sync().unwrap();
    let after = mount(&power_cut(&disk));
    assert_eq!(
        read_all(&after.root().lookup(b"stuck").unwrap()),
        vec![3u8; 30_000]
    );
    drop((stuck, kept));
}

/// A [`Disk`] that, while set to, asks its own mount for clean nodes from
/// inside every read: with the volume's lock held by the operation reading.
#[derive(Clone, Debug)]
struct Asking {
    disk: Disk,
    mount: Arc<Mutex<Option<std::sync::Weak<RwBtrfs<Asking>>>>>,
    answers: Arc<Mutex<Vec<u64>>>,
}

impl Device for Asking {
    fn read_at(&mut self, physical: u64, buf: &mut [u8], kind: ReadKind) -> Result<(), BtrfsError> {
        let mount = self
            .mount
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(fs) = mount.and_then(|weak| weak.upgrade()) {
            self.answers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(fs.drop_clean(u64::MAX));
        }
        self.disk.read_at(physical, buf, kind)
    }
}

impl ferrix_btrfs_write::WriteDevice for Asking {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        self.disk.write_at(physical, data)
    }

    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        self.disk.flush()
    }
}

/// Clean nodes are given up between operations, all of them in batches,
/// and counted as the lock goes; a volume an operation holds gives none and
/// is not waited for -- with the spinning parker here, a wait would never
/// end, since the holder is the one asking.
///
/// Verifies: L.btrfs.120, L.btrfs.121
#[test]
fn clean_nodes_go_between_operations_only() {
    let asking = Asking {
        disk: Disk::new(BLANK),
        mount: Arc::new(Mutex::new(None)),
        answers: Arc::new(Mutex::new(Vec::new())),
    };
    let fs = RwBtrfs::mount(
        asking.clone(),
        0x0800_0011,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    for i in 0..1000 {
        drop(make_file(&root, std::format!("file-{i}").as_bytes(), &[]));
    }
    fs.sync().unwrap();
    assert!(fs.clean_bytes() > 0, "a commit's nodes are counted clean");
    let mut batches = 0;
    while fs.drop_clean(u64::MAX) > 0 {
        batches += 1;
    }
    assert!(batches > 1, "the nodes went in one batch");
    assert_eq!(fs.clean_bytes(), 0);

    *asking.mount.lock().unwrap() = Some(Arc::downgrade(&fs));
    assert!(root.lookup(b"file-33").is_ok());
    *asking.mount.lock().unwrap() = None;
    let answers = asking.answers.lock().unwrap().clone();
    assert!(!answers.is_empty(), "the lookup read nothing");
    assert!(
        answers.iter().all(|&given| given == 0),
        "a busy volume gave nodes"
    );
    assert!(fs.clean_bytes() > 0, "the lookup's nodes are counted clean");
    assert!(fs.drop_clean(u64::MAX) > 0);
}

/// A mount's memory reservation that grants every growth until it is told
/// to refuse (`ferrix_btrfs_write::Reserve`, W1-c).
#[derive(Debug)]
struct Refusing(Arc<core::sync::atomic::AtomicBool>);

impl ferrix_btrfs_write::Reserve for Refusing {
    fn grow_to(&self, _frames: u64) -> bool {
        !self.0.load(core::sync::atomic::Ordering::Relaxed)
    }
    fn drawn(&self) -> u64 {
        0
    }
    fn most(&self) -> u64 {
        u64::MAX
    }
    fn within(&self, body: &mut dyn FnMut()) {
        body();
    }
    fn shrink(&self) {}
}

#[test]
fn a_commit_refused_for_memory_leaves_the_next_fsync_committing_the_names() {
    // The commit an fsync asks for is refused for memory before its first
    // change (W1-c): ENOMEM, and the transaction kept, the new name with
    // it. The next fsync must commit, not log the one inode: a log carries
    // no names, and the name would be lost to a power cut after an fsync
    // that answered success.
    let disk = Disk::new(BLANK);
    let refuse = Arc::new(core::sync::atomic::AtomicBool::new(false));
    let fs = RwBtrfs::mount_reserved(
        disk.clone(),
        0x0800_0014,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
        Some(Box::new(Refusing(Arc::clone(&refuse)))),
    )
    .unwrap();
    let root = fs.root();
    fs.sync().unwrap();
    let file = make_file(&root, b"named", &[]);
    refuse.store(true, core::sync::atomic::Ordering::Relaxed);
    assert_eq!(file.fsync(false), Err(Errno::ENOMEM));
    refuse.store(false, core::sync::atomic::Ordering::Relaxed);
    file.fsync(false).unwrap();
    let after = mount(&power_cut(&disk));
    assert!(
        after.root().lookup(b"named").is_ok(),
        "the name made before a refused commit was lost to a cut after the next fsync"
    );
}

/// A store that notes, at every [`Pages::dirty_changed`], the count its
/// source then answers, and whose reads can be made to fail as a writeback's
/// copy out of it then does.
#[derive(Debug, Default)]
struct Telling {
    heap: Option<HeapStorage>,
    told: Arc<Mutex<Vec<u64>>>,
    failing: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Debug)]
struct TellingPages {
    pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
    source: Option<Arc<dyn ferrix_vfs::tmpfs::PageSource>>,
    told: Arc<Mutex<Vec<u64>>>,
    failing: Arc<std::sync::atomic::AtomicBool>,
}

impl ferrix_vfs::tmpfs::Pages for TellingPages {
    fn read(&self, offset: u64, buf: &mut [u8]) -> ferrix_vfs::Result<()> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Errno::ENOMEM);
        }
        self.pages.read(offset, buf)
    }
    fn write(&self, offset: u64, data: &[u8]) -> ferrix_vfs::Result<()> {
        self.pages.write(offset, data)
    }
    fn discard_from(&self, offset: u64) {
        self.pages.discard_from(offset);
    }
    fn source_cut(&self) {
        self.pages.source_cut();
    }
    fn committed_bytes(&self) -> u64 {
        self.pages.committed_bytes()
    }
    fn resize(&self, len: u64) {
        self.pages.resize(len);
    }
    fn dirty_changed(&self) {
        if let Some(source) = &self.source {
            self.told.lock().unwrap().push(source.dirty_pages());
        }
    }
}

impl Storage for Telling {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        let pages = self.heap.as_ref().unwrap().allocate()?;
        Ok(self.wrap(pages, None))
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        let pages = self
            .heap
            .as_ref()
            .unwrap()
            .allocate_with(Arc::clone(&source))?;
        Ok(self.wrap(pages, Some(source)))
    }
    fn max_file_size(&self) -> u64 {
        self.heap.as_ref().unwrap().max_file_size()
    }
}

impl Telling {
    fn wrap(
        &self,
        pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
        source: Option<Arc<dyn ferrix_vfs::tmpfs::PageSource>>,
    ) -> Box<dyn ferrix_vfs::tmpfs::Pages> {
        Box::new(TellingPages {
            pages,
            source,
            told: Arc::clone(&self.told),
            failing: Arc::clone(&self.failing),
        })
    }
}

/// Every change of a file's dirty set tells its store, after the change, the
/// count its source answers then -- a write's marks, a writeback slice's take
/// and its failed return, a full writeback's take and its failed return, and
/// a truncation's cut -- and a read tells nothing (`docs/RSS-COUNTS.md` §9.4,
/// ledger 8919 M6).
///
/// Verifies: L.user.239
#[test]
fn every_change_of_a_dirty_set_tells_its_store_the_count_after_it() {
    let disk = Disk::new(BLANK);
    let storage = Arc::new(Telling {
        heap: Some(HeapStorage::new(1 << 30)),
        ..Telling::default()
    });
    let fs = RwBtrfs::mount(
        disk,
        0x0800_0015,
        Arc::clone(&storage) as Arc<dyn Storage>,
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let told = |storage: &Telling| storage.told.lock().unwrap().clone();
    let page = 4096_usize;
    // A write of 300 pages, more than a writeback slice's 256.
    let file = make_file(&fs.root(), b"told", &vec![7u8; 300 * page]);
    assert_eq!(
        told(&storage).last(),
        Some(&300),
        "the write's marks: {:?}",
        told(&storage)
    );
    // A read changes nothing and tells nothing.
    let before = told(&storage).len();
    let _ = read_all(&file);
    assert_eq!(told(&storage).len(), before, "a read told");
    // The writeback's copy fails: the slice's take, then its return; the full
    // writeback's take, then its return.
    storage.told.lock().unwrap().clear();
    storage
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(file.fsync(false).is_err(), "the writeback's copy fails");
    let failed = told(&storage);
    assert!(failed.contains(&44), "a slice's take: {failed:?}");
    assert!(failed.contains(&0), "a full writeback's take: {failed:?}");
    assert_eq!(failed.last(), Some(&300), "the failed returns: {failed:?}");
    assert!(
        failed.windows(2).any(|pair| pair == [44, 300]),
        "a failed slice's return: {failed:?}"
    );
    // Written back after all.
    storage.told.lock().unwrap().clear();
    storage
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    file.fsync(false).unwrap();
    assert_eq!(
        told(&storage).last(),
        Some(&0),
        "written back: {:?}",
        told(&storage)
    );
    // A truncation's cut: three pages marked, two cut away.
    assert_eq!(
        file.write_at(0, &vec![9u8; 3 * page], false).unwrap().0,
        3 * page
    );
    assert_eq!(told(&storage).last(), Some(&3));
    file.set_len(page as u64).unwrap();
    // The writeback of the page kept takes all three and returns the two
    // past the cut, which the cut then drops.
    let cut = told(&storage);
    assert!(
        cut.ends_with(&[3, 0, 2, 0]),
        "the truncation's cut: {cut:?}"
    );
}

/// A store that notes each cut and each word that the source holds it, and
/// at that word what the source reads in the page the cut fell in.
#[derive(Debug, Default)]
struct Cutting {
    heap: Option<HeapStorage>,
    seen: Arc<Mutex<Vec<Cut>>>,
}

/// What [`CuttingPages`] saw.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cut {
    /// `discard_from` at this offset.
    Discarded(u64),
    /// `source_cut`, and the source's bytes of the page the last cut fell
    /// in: how many from the page's start are not zero.
    SourceHolds(usize),
}

#[derive(Debug)]
struct CuttingPages {
    pages: Box<dyn ferrix_vfs::tmpfs::Pages>,
    source: Option<Arc<dyn ferrix_vfs::tmpfs::PageSource>>,
    seen: Arc<Mutex<Vec<Cut>>>,
}

impl ferrix_vfs::tmpfs::Pages for CuttingPages {
    fn read(&self, offset: u64, buf: &mut [u8]) -> ferrix_vfs::Result<()> {
        self.pages.read(offset, buf)
    }
    fn write(&self, offset: u64, data: &[u8]) -> ferrix_vfs::Result<()> {
        self.pages.write(offset, data)
    }
    fn discard_from(&self, offset: u64) {
        self.seen.lock().unwrap().push(Cut::Discarded(offset));
        self.pages.discard_from(offset);
    }
    fn source_cut(&self) {
        let at = self
            .seen
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|cut| match cut {
                Cut::Discarded(at) => Some(*at),
                Cut::SourceHolds(_) => None,
            })
            .expect("the source holds a cut nobody made");
        let mut page = vec![0xee_u8; 4096];
        let filled = self
            .source
            .as_ref()
            .expect("a store of a disk file has a source")
            .fill_range(at / 4096, &mut [&mut page[..]])
            .expect("the source reads the page the cut fell in");
        assert_eq!(filled, 1);
        let kept = page
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(0, |last| last + 1);
        self.seen.lock().unwrap().push(Cut::SourceHolds(kept));
        self.pages.source_cut();
    }
    fn committed_bytes(&self) -> u64 {
        self.pages.committed_bytes()
    }
    fn resize(&self, len: u64) {
        self.pages.resize(len);
    }
}

impl Storage for Cutting {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.heap.as_ref().unwrap().allocate()
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        let pages = self
            .heap
            .as_ref()
            .unwrap()
            .allocate_with(Arc::clone(&source))?;
        Ok(Box::new(CuttingPages {
            pages,
            source: Some(source),
            seen: Arc::clone(&self.seen),
        }))
    }
    fn max_file_size(&self) -> u64 {
        self.heap.as_ref().unwrap().max_file_size()
    }
}

/// A truncation tells the store that the source holds the cut, once for the
/// cut it made and after the volume took it: at that word the volume reads
/// the file's bytes up to the cut and zeros from it on, in the page the cut
/// falls in too, so a store that drops a page past the cut may fill it from
/// the volume again. A cut to nothing reads nothing at all there.
///
/// Verifies: H.QUOTA.12
#[test]
fn a_truncation_tells_the_store_when_the_volume_holds_the_cut() {
    let disk = Disk::new(BLANK);
    let storage = Arc::new(Cutting {
        heap: Some(HeapStorage::new(1 << 30)),
        ..Cutting::default()
    });
    let fs = RwBtrfs::mount(
        disk,
        0x0800_0016,
        Arc::clone(&storage) as Arc<dyn Storage>,
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    let seen = |storage: &Cutting| storage.seen.lock().unwrap().clone();
    let file = make_file(&fs.root(), b"cut", &vec![7u8; 3 * 4096]);
    file.fsync(false).unwrap();
    assert_eq!(seen(&storage), [], "a write cut something");

    // Inside the second page: 904 bytes of it are left, and zeros after.
    file.set_len(5000).unwrap();
    assert_eq!(
        seen(&storage),
        [Cut::Discarded(5000), Cut::SourceHolds(904)],
        "a cut inside a page"
    );
    // Grown past the cut and written there: no cut, and no word of one.
    let _ = file.write_at(6000, &[9u8; 100], false).unwrap();
    file.fsync(false).unwrap();
    assert_eq!(seen(&storage).len(), 2, "a write past a cut told of a cut");

    // To nothing, as `O_TRUNC` does: the volume reads nothing there.
    file.set_len(0).unwrap();
    assert_eq!(
        seen(&storage).get(2..),
        Some(&[Cut::Discarded(0), Cut::SourceHolds(0)][..]),
        "a cut to nothing"
    );
    // And what is written after it reads back from the volume.
    let _ = file.write_at(0, b"1840\n", false).unwrap();
    file.fsync(false).unwrap();
    assert_eq!(read_all(&file), b"1840\n");
}

/// One rotten byte in a file's data, read through both mounts: neither may
/// hand it to a program as if it were the file's.
///
/// Verifies: L.btrfs.137, L.btrfs.141
#[test]
fn a_rotten_data_sector_is_eio_on_both_mounts() {
    let disk = Disk::new(BLANK);
    let data: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
    {
        let fs = mount(&disk);
        let _ = make_file(&fs.root(), b"file", &data);
        fs.sync().unwrap();
    }
    // The one place the first block of the file is on the disk.
    let first: [u8; BLOCK] = data[..BLOCK].try_into().unwrap();
    let mut hits = 0;
    for block in disk.0.lock().unwrap().values_mut() {
        if *block == first {
            block[100] ^= 0x10;
            hits += 1;
        }
    }
    assert_eq!(hits, 1, "file data has one copy");
    let mut page = vec![0u8; BLOCK];
    let reader = crate::Btrfs::mount(disk.clone(), 1, storage()).unwrap();
    let file = reader.root().lookup(b"file").unwrap();
    assert_eq!(file.read_at(0, &mut page), Err(Errno::EIO), "read-only");
    let fs = mount(&disk);
    let file = fs.root().lookup(b"file").unwrap();
    let answer = file.read_at(0, &mut page);
    assert_eq!(answer, Err(Errno::EIO), "writable mount");
    // A cut that keeps part of the bad sector is refused before the cache is
    // cut, and the mount goes on; writing the sector anew mends it.
    assert_eq!(file.set_len(2000), Err(Errno::EIO));
    assert_eq!(file.metadata().size, data.len() as u64);
    let mut next = vec![0u8; BLOCK];
    assert_eq!(file.read_at(BLOCK as u64, &mut next), Ok(BLOCK));
    assert!(next == data[BLOCK..2 * BLOCK]);
    let _ = file.write_at(0, &first, false).unwrap();
    file.set_len(2000).unwrap();
    fs.sync().unwrap();
    assert!(read_all(&file) == data[..2000]);
}

/// A file grown by `fsync`ed appends until its data needs a chunk of its own:
/// the power may go after any of them.
///
/// Verifies: L.btrfs.145, H.STORE.4
#[test]
fn an_fsync_into_a_new_chunk_survives_a_cut() {
    const STEP: usize = 1 << 20;
    let disk = Disk::new(BLANK);
    let fs = mount(&disk);
    let file = make_file(&fs.root(), b"file", b"");
    fs.sync().unwrap();
    for step in 0..15u8 {
        let at = u64::from(step) * STEP as u64;
        let _ = file.write_at(at, &vec![step + 1; STEP], false).unwrap();
        file.fsync(false).unwrap();
        let after = mount(&power_cut(&disk));
        let found = read_all(&after.root().lookup(b"file").unwrap());
        assert_eq!(found.len(), (usize::from(step) + 1) * STEP);
        assert!(
            found
                .chunks(STEP)
                .zip(1..)
                .all(|(mib, n)| mib.iter().all(|&b| b == n))
        );
    }
}

/// A clock that runs what a test left with it, once, when the time is asked:
/// another thread's turn between an operation's start and its lock.
#[derive(Default)]
struct Between(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl core::fmt::Debug for Between {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Between")
    }
}

impl Clock for Between {
    fn now(&self) -> Timespec {
        let turn = self.0.lock().unwrap().take();
        if let Some(turn) = turn {
            turn();
        }
        Fixed.now()
    }
}

/// Do `change` to a volume holding `file` and `other`, both committed, with a
/// sync of the whole mount just before it takes the volume; then `fsync` the
/// file `change` answers, cut the power, and mount what is left.
fn changed_beside_a_sync(
    change: impl FnOnce(&Arc<dyn Inode>) -> Arc<dyn Inode>,
) -> Arc<RwBtrfs<Disk>> {
    let disk = Disk::new(BLANK);
    let clock = Arc::new(Between::default());
    let fs = RwBtrfs::mount(
        disk.clone(),
        0x0800_0010,
        storage(),
        Arc::clone(&clock) as Arc<dyn Clock>,
        &SpinParker,
        notice,
    )
    .unwrap();
    let root = fs.root();
    drop(make_file(&root, b"file", b"one"));
    let other = make_file(&root, b"other", b"two");
    fs.sync().unwrap();
    // Something for the sync to commit.
    let _ = other.write_at(0, b"new", false).unwrap();
    let turn = Arc::clone(&fs);
    *clock.0.lock().unwrap() = Some(Box::new(move || turn.sync().unwrap()));
    let changed = change(&root);
    assert!(clock.0.lock().unwrap().is_none(), "the sync had its turn");
    changed.fsync(false).unwrap();
    mount(&power_cut(&disk))
}

/// Verifies: L.btrfs.147
#[test]
fn a_name_made_beside_a_sync_is_committed_by_its_fsync() {
    let after = changed_beside_a_sync(|root| root.create(b"new", NewNode::Regular, 0o644).unwrap());
    assert!(after.root().lookup(b"new").is_ok(), "created");
    let after = changed_beside_a_sync(|root| {
        let file = root.lookup(b"file").unwrap();
        root.link(b"new", &file).unwrap();
        file
    });
    assert_eq!(read_all(&after.root().lookup(b"new").unwrap()), b"one");
    let after = changed_beside_a_sync(|root| {
        root.rename(b"file", root, b"new", false).unwrap();
        root.lookup(b"new").unwrap()
    });
    assert_eq!(read_all(&after.root().lookup(b"new").unwrap()), b"one");
    let after = changed_beside_a_sync(|root| {
        root.unlink(b"file").unwrap();
        root.lookup(b"other").unwrap()
    });
    assert!(after.root().lookup(b"file").is_err(), "removed");
}

/// A store that hands the test the source it was made over.
#[derive(Debug)]
struct Sourced {
    heap: HeapStorage,
    source: Arc<Mutex<Option<Arc<dyn ferrix_vfs::tmpfs::PageSource>>>>,
}

impl Storage for Sourced {
    fn allocate(&self) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        self.heap.allocate()
    }
    fn allocate_with(
        &self,
        source: Arc<dyn ferrix_vfs::tmpfs::PageSource>,
    ) -> ferrix_vfs::Result<Box<dyn ferrix_vfs::tmpfs::Pages>> {
        *self
            .source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&source));
        self.heap.allocate_with(source)
    }
    fn max_file_size(&self) -> u64 {
        self.heap.max_file_size()
    }
}

/// A disk whose next read fails, and the ones after it do not.
#[derive(Clone, Debug)]
struct FailsOnce {
    disk: Disk,
    fail_next: Arc<core::sync::atomic::AtomicBool>,
}

impl Device for FailsOnce {
    fn read_at(&mut self, physical: u64, buf: &mut [u8], kind: ReadKind) -> Result<(), BtrfsError> {
        // The file's data alone: a node has a second copy to be read from.
        if matches!(kind, ReadKind::Data)
            && self
                .fail_next
                .swap(false, core::sync::atomic::Ordering::Relaxed)
        {
            return Err(BtrfsError::DeviceRead { physical });
        }
        self.disk.read_at(physical, buf, kind)
    }
}

impl ferrix_btrfs_write::WriteDevice for FailsOnce {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        self.disk.write_at(physical, data)
    }
    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        Ok(())
    }
}

/// A run whose read fails is read again a page at a time, into buffers that
/// hold what they held before: a page past the volume's own size, of a file
/// that is longer in memory, is zeros, and not those bytes.
#[test]
fn a_run_read_again_by_the_page_leaves_nothing_of_the_buffer() {
    let fail_next = Arc::new(core::sync::atomic::AtomicBool::new(false));
    let storage = Sourced {
        heap: HeapStorage::new(1 << 30),
        source: Arc::default(),
    };
    let source = Arc::clone(&storage.source);
    let fs = RwBtrfs::mount(
        FailsOnce {
            disk: Disk::new(BLANK),
            fail_next: Arc::clone(&fail_next),
        },
        0x0800_0021,
        Arc::new(storage),
        Arc::new(Fixed),
        &SpinParker,
        notice,
    )
    .unwrap();
    // One page and a half on the volume.
    let file = make_file(&fs.root(), b"short", &[9_u8; 6144]);
    fs.sync().unwrap();
    let source = source
        .lock()
        .unwrap()
        .clone()
        .expect("the file has a store");
    let mut buffer = vec![0xEE_u8; 4 * 4096];
    fail_next.store(true, core::sync::atomic::Ordering::Relaxed);
    let mut pages: Vec<&mut [u8]> = buffer
        .as_chunks_mut::<4096>()
        .0
        .iter_mut()
        .map(<[u8; 4096]>::as_mut_slice)
        .collect();
    assert_eq!(source.fill_range(0, &mut pages), Ok(4));
    assert!(
        !fail_next.load(core::sync::atomic::Ordering::Relaxed),
        "the run's read did not fail, so the pages were not read one by one"
    );
    assert!(buffer[..6144].iter().all(|&byte| byte == 9));
    assert!(
        buffer[6144..].iter().all(|&byte| byte == 0),
        "a page past the volume's size kept what its buffer held"
    );
    drop(file);
}

/// A reservation that counts how often it was asked to grow: once by every
/// operation that changes the volume, and never by a read.
#[derive(Debug)]
struct Counted(Arc<std::sync::atomic::AtomicU64>);

impl ferrix_btrfs_write::Reserve for Counted {
    fn grow_to(&self, _frames: u64) -> bool {
        let _ = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }
    fn drawn(&self) -> u64 {
        0
    }
    fn most(&self) -> u64 {
        u64::MAX
    }
    fn within(&self, body: &mut dyn FnMut()) {
        body();
    }
    fn shrink(&self) {}
}

/// The last source a [`Sourced`] store was made over.
fn last_source(
    kept: &Mutex<Option<Arc<dyn ferrix_vfs::tmpfs::PageSource>>>,
) -> Arc<dyn ferrix_vfs::tmpfs::PageSource> {
    kept.lock().unwrap().clone().expect("a file has a store")
}

/// A page-in runs on the stack of a fault, so it only reads: a file whose
/// last user has gone is deleted by the next other use of the volume (F-168).
///
/// Verifies: L.btrfs.154
#[test]
fn a_page_in_deletes_no_file_whose_last_user_has_gone() {
    let asked = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let storage = Sourced {
        heap: HeapStorage::new(1 << 30),
        source: Arc::default(),
    };
    let source = Arc::clone(&storage.source);
    let fs = RwBtrfs::mount_reserved(
        Disk::new(BLANK),
        0x0800_0022,
        Arc::new(storage),
        Arc::new(Fixed),
        &SpinParker,
        QUIET,
        Some(Box::new(Counted(Arc::clone(&asked)))),
    )
    .unwrap();
    let root = fs.root();
    let gone = make_file(&root, b"gone", &[1u8; 50_000]);
    let kept = make_file(&root, b"kept", &[2u8; 4096]);
    let source = last_source(&source);
    fs.sync().unwrap();
    root.unlink(b"gone").unwrap();
    drop(gone);
    let changes = || asked.load(std::sync::atomic::Ordering::Relaxed);
    let before = changes();
    let mut page = vec![0u8; 4096];
    source.fill(0, &mut page).unwrap();
    assert_eq!(page, vec![2u8; 4096]);
    assert_eq!(changes(), before, "the page-in changed the volume");
    assert!(root.lookup(b"kept").is_ok());
    assert!(changes() > before, "and the next use did not delete it");
    drop(kept);
}

/// How often `a_page_in_leaves_a_short_volume_to_others`'s mount said that
/// its reload ran out of memory.
static TOLD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What aborts a transaction reloads the volume before it lets go, so a
/// page-in after it reads; and one that meets a volume whose reload ran out
/// of memory answers `ENOMEM` and leaves the reload to others, who are told
/// (F-168).
///
/// Verifies: L.btrfs.155
#[test]
fn a_page_in_leaves_a_short_volume_to_others() {
    use std::sync::atomic::Ordering::Relaxed;
    for short in [false, true] {
        let (fail, starve) = (Arc::default(), Arc::default());
        let clock = Arc::new(Stepping::default());
        let storage = Sourced {
            heap: HeapStorage::new(1 << 30),
            source: Arc::default(),
        };
        let source = Arc::clone(&storage.source);
        let fs = RwBtrfs::mount(
            Failing {
                disk: Disk::new(BLANK),
                fail: Arc::clone(&fail),
                fail_reads: Arc::default(),
                starve_reads: Arc::clone(&starve),
            },
            0x0800_0023,
            Arc::new(storage),
            Arc::clone(&clock) as Arc<dyn Clock>,
            &SpinParker,
            QUIET,
        )
        .unwrap();
        fs.tell_when_short(|| {
            let _ = TOLD.fetch_add(1, Relaxed);
        });
        let root = fs.root();
        let kept = make_file(&root, b"kept", &[3u8; 4096]);
        let source = last_source(&source);
        fs.sync().unwrap();
        drop(make_file(&root, b"lost", &[4u8; 4096]));
        fail.store(true, Relaxed);
        starve.store(short, Relaxed);
        assert_eq!(fs.sync(), Err(Errno::EIO));
        fail.store(false, Relaxed);
        starve.store(false, Relaxed);
        let mut page = vec![0u8; 4096];
        if short {
            assert_eq!(TOLD.load(Relaxed), 1, "the host was not told, once");
            // Past the pause, when any other use would reload it.
            clock.advance_ms(1000);
            for _ in 0..3 {
                assert_eq!(source.fill(0, &mut page), Err(Errno::ENOMEM));
            }
            assert!(!fs.read_again(), "a reload is owed with memory back");
        } else {
            assert_eq!(TOLD.load(Relaxed), 0);
        }
        source.fill(0, &mut page).unwrap();
        assert_eq!(page, vec![3u8; 4096]);
        drop(kept);
    }
}

/// A deletion refused for memory loses no file to the next mount and fails no
/// operation that came by: two queued, and a third replaced while nothing
/// holds it, are all gone once memory is back.
///
/// Verifies: L.btrfs.156
#[test]
fn a_deletion_refused_for_memory_is_made_by_a_later_operation() {
    use core::sync::atomic::Ordering::Relaxed;
    let disk = Disk::new(BLANK);
    let refuse = Arc::new(core::sync::atomic::AtomicU32::new(0));
    let fs = RwBtrfs::mount_reserved(
        disk.clone(),
        0x0800_0014,
        storage(),
        Arc::new(Fixed),
        &SpinParker,
        notice,
        Some(Box::new(RefusingAfter(Arc::clone(&refuse)))),
    )
    .unwrap();
    let root = fs.root();
    let held = [b"a", b"b"].map(|name| make_file(&root, name, b"held"));
    let third = make_file(&root, b"state", b"old").metadata().ino;
    let _ = make_file(&root, b"state.new", b"new");
    root.unlink(b"a").unwrap();
    root.unlink(b"b").unwrap();
    fs.sync().unwrap();
    let inos = held.each_ref().map(|file| file.metadata().ino);
    drop(held);
    // Every growth refused: the lookup, which asks none, goes on.
    refuse.store(1, Relaxed);
    assert_eq!(root.lookup(b"none").unwrap_err(), Errno::ENOENT);
    refuse.store(0, Relaxed);
    assert!(inos.iter().all(|ino| committed(&disk, *ino)));
    // The rename's own growth is the third: the queue's two deletions and it
    // are granted, and the deletion of what it replaced is not.
    refuse.store(4, Relaxed);
    root.rename(b"state.new", &root, b"state", true)
        .expect("the rename was made, whatever became of the old file");
    refuse.store(0, Relaxed);
    assert_eq!(read_all(&root.lookup(b"state").unwrap()), b"new");
    fs.sync().unwrap();
    for ino in inos.into_iter().chain([third]) {
        assert!(!committed(&disk, ino), "inode {ino} stayed");
    }
}

/// A deletion refused because the file cannot be read is not asked for again by
/// every later operation: its orphan item stays, and the next writable mount
/// deletes it.
///
/// Verifies: L.btrfs.156
#[test]
fn a_deletion_refused_for_damage_waits_for_the_next_mount() {
    use core::sync::atomic::Ordering::Relaxed;
    let disk = Disk::new(BLANK);
    let fail_reads = Arc::default();
    let mount = |disk: Disk| {
        RwBtrfs::mount(
            Failing {
                disk,
                fail: Arc::default(),
                fail_reads: Arc::clone(&fail_reads),
                starve_reads: Arc::default(),
            },
            0x0800_0014,
            storage(),
            Arc::new(Fixed),
            &SpinParker,
            QUIET,
        )
        .unwrap()
    };
    let fs = mount(disk.clone());
    let root = fs.root();
    let held = make_file(&root, b"a", b"held");
    let ino = held.metadata().ino;
    root.unlink(b"a").unwrap();
    fs.sync().unwrap();
    // With nothing of the tree in memory, the deletion has to read it.
    while fs.drop_clean(u64::MAX) != 0 {}
    drop(held);
    fail_reads.store(true, Relaxed);
    assert!(root.lookup(b"none").is_err());
    fail_reads.store(false, Relaxed);
    assert_eq!(root.lookup(b"none").unwrap_err(), Errno::ENOENT);
    fs.sync().unwrap();
    assert!(
        committed(&disk, ino),
        "the refused deletion was asked again"
    );
    drop(root);
    drop(fs);
    let fs = mount(disk.clone());
    fs.sync().unwrap();
    assert!(!committed(&disk, ino), "the next mount left the orphan");
}

/// A reservation that refuses every growth from the `n`th on, for `n` above
/// zero; it counts them down.
#[derive(Debug)]
struct RefusingAfter(Arc<core::sync::atomic::AtomicU32>);

impl ferrix_btrfs_write::Reserve for RefusingAfter {
    fn grow_to(&self, _frames: u64) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        match self.0.load(Relaxed) {
            0 => true,
            1 => false,
            left => {
                self.0.store(left - 1, Relaxed);
                true
            }
        }
    }
    fn drawn(&self) -> u64 {
        0
    }
    fn most(&self) -> u64 {
        u64::MAX
    }
    fn within(&self, body: &mut dyn FnMut()) {
        body();
    }
    fn shrink(&self) {}
}
