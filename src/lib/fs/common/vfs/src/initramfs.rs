//! Unpacking a cpio archive into a namespace.
//!
//! What Linux's `init/initramfs.c` does, through the same operations a
//! program would use — `mkdir`, `open(O_CREAT|O_EXCL)`, `write`, `symlink`,
//! `link`, `mknod` — so the archive exercises the VFS rather than a private
//! shortcut into tmpfs, and so it would unpack the same way into any
//! filesystem.
//!
//! # Following Linux where an archive is odd
//!
//! * **An entry whose name would escape the root** — absolute, or with a
//!   `..` component — is skipped and counted, not honoured. An initramfs is
//!   built by the build, but it is still a file.
//! * **An existing name** is replaced: the old one is removed first. A
//!   directory that already exists is kept and has its attributes updated.
//! * **A directory with entries where the archive has something else**
//!   (a link or a file) cannot be removed, and is moved aside instead, to
//!   `<name>.ferrix-old` (or `.ferrix-old.1` to `.9` when that is taken), so
//!   the archive's entry takes the name and nothing in the directory is
//!   lost. Only an unpack onto a filesystem that already holds files meets
//!   it: the kernel's install onto a btrfs root a user has written to
//!   (`src/kernel/extensions/personality/linux/fs/root_disk.rs`). [`unpack_over`] names each one.
//! * **Hard links.** newc gives every name of a multiply-linked file the same
//!   inode number and puts the data on one of them, conventionally the last.
//!   The first name creates the file; later names link to it, and any that
//!   carry data write it.
//! * **Directory timestamps** are applied at the end, because creating each
//!   child updates its directory's modification time.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::fmt;

use ferrix_cpio::{Archive, CpioError, Entry, FileType as CpioType};
use ferrix_linux_abi::errno::Errno;

use crate::file::OpenFlags;
use crate::namespace::{Context, Namespace, RenameMode};
use crate::node::{FileType, NewNode, SetAttributes, Timespec};

/// Encode a device number as a 64-bit `dev_t`, the way `makedev(3)` does.
#[must_use]
pub const fn makedev(major: u32, minor: u32) -> u64 {
    let major = major as u64;
    let minor = minor as u64;
    ((major & 0xfff) << 8) | ((major & !0xfff) << 32) | (minor & 0xff) | ((minor & !0xff) << 12)
}

/// What an unpack made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unpacked {
    /// Directories created.
    pub directories: u32,
    /// Regular files created.
    pub files: u32,
    /// Symbolic links created.
    pub symlinks: u32,
    /// Further names given to a file already created.
    pub hard_links: u32,
    /// Device nodes, pipes and sockets created.
    pub nodes: u32,
    /// Bytes of file content written.
    pub bytes: u64,
    /// Entries refused for a name that would escape the root, or of a kind
    /// there is nothing to make of.
    pub skipped: u32,
    /// Entries left out because they are pid 1's inputs ([`is_init_input`]),
    /// which the kernel's init reads from the archive and nothing unpacks.
    pub init_inputs: u32,
    /// Directories with entries moved aside to `<name>.ferrix-old` for an
    /// entry that is not a directory (the module comment).
    pub set_aside: u32,
}

/// The suffix a directory moved aside gets, before any `.1` to `.9`.
pub const SET_ASIDE: &[u8] = b".ferrix-old";

/// The directory an image carries pid 1's inputs under: the program, the
/// script for its `sh -c` and the list of commands that `cargo xtask` once
/// compiled into the kernel (`src/kernel/core/init.rs`). Read from the archive
/// by the kernel, never created in a filesystem it is unpacked into.
pub const INIT_INPUTS: &[u8] = b".ferrix";

/// Whether `name`, as an archive gives it, is [`INIT_INPUTS`] or anything
/// beneath it, matched as [`unpack`] matches a name: `./` and `/` prefixes
/// and trailing `/` taken off.
#[must_use]
pub fn is_init_input(name: &str) -> bool {
    let name = normalise(name);
    name == INIT_INPUTS
        || name
            .strip_prefix(INIT_INPUTS)
            .is_some_and(|rest| rest.starts_with(b"/"))
}

/// An entry of the archive beneath [`INIT_INPUTS`], as the kernel's init is
/// given it to judge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitEntry<'a> {
    /// Its name relative to the root, normalised as [`unpack`] does.
    pub name: &'a [u8],
    /// Whether it is a regular file.
    pub regular: bool,
    /// Whether it is a directory.
    pub directory: bool,
    /// Its link count, as the archive gives it.
    pub links: u32,
    /// Its bytes, borrowed from the archive.
    pub data: &'a [u8],
}

/// Each entry of `archive` that [`is_init_input`], in the archive's order,
/// up to its first malformed header (which [`unpack`] refuses anyway).
pub fn init_entries(archive: &[u8]) -> impl Iterator<Item = InitEntry<'_>> {
    Archive::new(archive)
        .entries()
        .map_while(Result::ok)
        .filter(|entry| entry.is_safe_path() && is_init_input(entry.name))
        .map(|entry| InitEntry {
            name: normalise(entry.name),
            regular: entry.is_file(),
            directory: entry.is_dir(),
            links: entry.nlink,
            data: entry.data,
        })
}

/// The bytes of the regular file `name` in `archive`, normalised as [`unpack`]
/// does; `None` past its first malformed header, as [`init_entries`].
#[must_use]
pub fn file_named<'a>(archive: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    ferrix_cpio::file_named(archive, name)
}

/// Why an unpack stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnpackError {
    /// The archive itself is malformed.
    Archive(CpioError),
    /// The archive's bytes could not be read, or there is no memory to read them to.
    Unread(Errno),
    /// An entry could not be created.
    Entry {
        /// Its position in the archive, from zero; `usize::MAX` for a
        /// directory's timestamps, applied after every entry.
        index: usize,
        /// Its name relative to the root, without `./`: empty for the root.
        name: Vec<u8>,
        /// What the VFS said.
        errno: Errno,
    },
}

impl fmt::Display for UnpackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnpackError::Archive(why) => write!(f, "the archive is malformed: {why}"),
            UnpackError::Unread(errno) => {
                write!(f, "the archive could not be read: errno {}", errno.0)
            }
            UnpackError::Entry { index, name, errno } => {
                let name = core::str::from_utf8(name).unwrap_or("(not UTF-8)");
                if *index == usize::MAX {
                    write!(
                        f,
                        "the times of directory /{name} could not be set: errno {}",
                        errno.0
                    )
                } else {
                    write!(
                        f,
                        "entry {index}, /{name}, could not be created: errno {}",
                        errno.0
                    )
                }
            }
        }
    }
}

/// State carried across entries.
struct Unpacker<'a> {
    ns: &'a Namespace,
    ctx: &'a Context,
    made: Unpacked,
    /// The first name of each multiply-linked file, by `(major, minor, ino)`.
    links: BTreeMap<(u32, u32, u32), Vec<u8>>,
    /// Directory timestamps to apply once everything is in place.
    directory_times: Vec<(Vec<u8>, Timespec)>,
    /// Each directory moved aside, as `(name, the name it now has)`.
    set_aside: Vec<(Vec<u8>, Vec<u8>)>,
}

/// Unpack `archive` beneath `ctx.root`.
///
/// # Errors
///
/// [`UnpackError`]: the first malformed header or the first entry the VFS
/// refused. What was created before it stays.
pub fn unpack(ns: &Namespace, ctx: &Context, archive: &[u8]) -> Result<Unpacked, UnpackError> {
    unpack_over(ns, ctx, archive).map(|(made, _)| made)
}

/// What [`unpack_over`] moved aside: each directory's name and the name it
/// has now.
pub type SetAside = Vec<(Vec<u8>, Vec<u8>)>;

/// [`unpack`], with the name of each directory with entries it moved aside
/// for an archive entry that is not a directory, and where it put it (the
/// module comment): for an unpack onto files a user has written to, which
/// says what it moved.
///
/// # Errors
///
/// As [`unpack`]'s.
pub fn unpack_over(
    ns: &Namespace,
    ctx: &Context,
    archive: &[u8],
) -> Result<(Unpacked, SetAside), UnpackError> {
    let mut unpacker = Unpacker::new(ns, ctx);
    for (index, entry) in Archive::new(archive).entries().enumerate() {
        let entry = entry.map_err(UnpackError::Archive)?;
        unpacker.take(index, &entry, &mut Rest::none())?;
    }
    unpacker.finish()
}

/// An archive nobody holds whole: `read` fills the buffer it is given from an offset.
pub trait Source {
    /// The archive's length in bytes.
    fn length(&self) -> usize;
    /// Fill `into` from `offset`, which with its length lies inside [`Source::length`].
    ///
    /// # Errors
    ///
    /// Whatever the bytes could not be read for.
    fn read(&self, offset: usize, into: &mut [u8]) -> crate::Result<()>;
}

/// The bytes of an entry's start read at a time: its header, its name, and of a link its
/// whole target.
const HEAD_BYTES: usize = 12 << 10;
const _: () = assert!(
    HEAD_BYTES >= ferrix_cpio::MAX_HEAD + 4096,
    "a head and a page of names fit"
);

/// The bytes of a file read at a time after those.
const CHUNK_BYTES: usize = 64 << 10;

/// A [`Source`]'s entries in order, each lent with what it has past the bytes read first.
fn each_head(
    source: &dyn Source,
    mut take: impl FnMut(usize, &Entry<'_>, &mut Rest<'_>) -> Result<(), UnpackError>,
) -> Result<(), UnpackError> {
    let mut buffer: Vec<u8> = Vec::new();
    buffer
        .try_reserve_exact(HEAD_BYTES + CHUNK_BYTES)
        .map_err(|_| UnpackError::Unread(Errno::ENOMEM))?;
    // NOALLOC: reserved just above.
    buffer.resize(HEAD_BYTES + CHUNK_BYTES, 0);
    let (start, chunk) = buffer.split_at_mut(HEAD_BYTES);
    let total = source.length();
    let mut offset = 0_usize;
    for index in 0..ferrix_cpio::MAX_ENTRIES {
        let held = total.saturating_sub(offset).min(HEAD_BYTES);
        let part = start.get_mut(..held).unwrap_or_default();
        source.read(offset, part).map_err(UnpackError::Unread)?;
        let Some(head) = ferrix_cpio::head_at(part, offset, total).map_err(UnpackError::Archive)?
        else {
            return Ok(());
        };
        let had = head.entry.data.len();
        let mut rest = Rest {
            source: Some(source),
            at: head.data_at.saturating_add(had),
            left: head.data_len.saturating_sub(had),
            chunk: &mut *chunk,
        };
        take(index, &head.entry, &mut rest)?;
        offset = head.next;
    }
    Err(UnpackError::Archive(CpioError::TooManyEntries))
}

/// [`unpack`] of an archive read a piece at a time, so that no more than one piece of it
/// is in memory beside the files made of it. The entry called `but`, normalised, is passed
/// over and counted nowhere.
///
/// # Errors
///
/// As [`unpack`]'s, and [`UnpackError::Unread`].
pub fn unpack_from(
    ns: &Namespace,
    ctx: &Context,
    source: &dyn Source,
    but: Option<&[u8]>,
) -> Result<Unpacked, UnpackError> {
    let mut unpacker = Unpacker::new(ns, ctx);
    each_head(source, |index, entry, rest| {
        if but.is_some_and(|but| normalise(entry.name) == but) {
            return Ok(());
        }
        unpacker.take(index, entry, rest)
    })?;
    unpacker.finish().map(|(made, _)| made)
}

/// The entries of `source` whose names, normalised, `keep` holds of, as an archive of
/// their own: what is read by name of an archive [`unpack_from`] unpacks.
///
/// # Errors
///
/// As [`unpack_from`]'s.
pub fn picked_from(
    source: &dyn Source,
    keep: impl Fn(&[u8]) -> bool,
) -> Result<Vec<u8>, UnpackError> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let no_room = |_| UnpackError::Unread(Errno::ENOMEM);
    let mut end = 0_usize;
    each_head(source, |_, entry, rest| {
        let after = rest.at.saturating_add(rest.left).next_multiple_of(4);
        if keep(normalise(entry.name)) {
            spans.try_reserve(1).map_err(no_room)?;
            // NOALLOC: reserved just above.
            spans.push((entry.header_offset, after));
        }
        end = after;
        Ok(())
    })?;
    // The trailer, and whatever pads the archive after it.
    spans.try_reserve(1).map_err(no_room)?;
    // NOALLOC: reserved just above.
    spans.push((end, source.length()));
    let mut picked: Vec<u8> = Vec::new();
    for (from, to) in spans {
        let had = picked.len();
        let length = to.min(source.length()).saturating_sub(from);
        picked.try_reserve_exact(length).map_err(no_room)?;
        // NOALLOC: reserved just above.
        picked.resize(had.saturating_add(length), 0);
        source
            .read(from, picked.get_mut(had..).unwrap_or_default())
            .map_err(UnpackError::Unread)?;
    }
    Ok(picked)
}

/// What a file has past the bytes its [`Entry`] holds, read a piece at a time.
struct Rest<'a> {
    /// What it is read from; `None` for an entry that holds all of its bytes.
    source: Option<&'a dyn Source>,
    /// The archive offset of the next piece.
    at: usize,
    /// The bytes left.
    left: usize,
    /// Where a piece is read to.
    chunk: &'a mut [u8],
}

impl Rest<'_> {
    /// Of an entry whose data is all there.
    fn none() -> Rest<'static> {
        Rest {
            source: None,
            at: 0,
            left: 0,
            chunk: &mut [],
        }
    }

    /// The next piece, or `None` past the last.
    fn next(&mut self) -> crate::Result<Option<&[u8]>> {
        let length = self.left.min(self.chunk.len());
        let (Some(source), 1..) = (self.source, length) else {
            return Ok(None);
        };
        let piece = self.chunk.get_mut(..length).ok_or(Errno::EIO)?;
        source.read(self.at, piece)?;
        self.at = self.at.saturating_add(length);
        self.left = self.left.saturating_sub(length);
        Ok(Some(piece))
    }
}

/// The names an unpack of `archive` makes, relative to the root and in the
/// archive's order: every safe name but the root's and pid 1's inputs. What
/// a check of [`remove`] looks for afterwards. Stops at the first entry that
/// does not parse.
pub fn unpacked_names(archive: &[u8]) -> impl Iterator<Item = &[u8]> {
    Archive::new(archive)
        .entries()
        .map_while(Result::ok)
        .filter(|entry| entry.is_safe_path() && !is_init_input(entry.name))
        .map(|entry| normalise(entry.name))
        .filter(|name| !name.is_empty())
}

/// What [`remove`] took out of a namespace, and what it left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Removed {
    /// Names removed: files, links, nodes and empty directories.
    pub removed: u32,
    /// Names left: those `spare` keeps, a directory something is mounted on
    /// or that still holds a kept name, and any other the namespace refused.
    pub kept: u32,
}

/// Remove from `ns` what unpacking `archive` there made: the archive's own
/// names, so what was put there after the unpack is no concern of it.
///
/// Every file, link and node first, in the archive's order; then the
/// directories in the reverse of it, so each one's contents go before it. A
/// name `spare` keeps stays, and so does every directory above it, which
/// the namespace refuses to remove (`ENOTEMPTY`), as it refuses one with a
/// filesystem mounted on it (`EBUSY`). Pid 1's inputs, which nothing
/// unpacked, are passed over. What the kernel gives the tmpfs root's pages
/// back with once `/` is on a disk (`src/kernel/extensions/personality/linux/fs/mod.rs`); a file
/// still open or mapped lives on as any removed file does.
///
/// # Errors
///
/// `EIO` for an archive that does not parse, which an unpack would already
/// have refused; `ENOMEM` when the directories' list cannot be held.
pub fn remove(
    ns: &Namespace,
    ctx: &Context,
    archive: &[u8],
    spare: &dyn Fn(&[u8]) -> bool,
) -> crate::Result<Removed> {
    let mut done = Removed::default();
    let mut directories: Vec<&[u8]> = Vec::new();
    let mut count = |result: crate::Result<()>| match result {
        Ok(()) => done.removed = done.removed.saturating_add(1),
        // A second name of a hard-linked file, or a name already gone.
        Err(Errno::ENOENT) => {}
        Err(_) => done.kept = done.kept.saturating_add(1),
    };
    for entry in Archive::new(archive).entries() {
        let entry = entry.map_err(|_| Errno::EIO)?;
        if !entry.is_safe_path() || is_init_input(entry.name) {
            continue;
        }
        let path = normalise(entry.name);
        if path.is_empty() {
            continue;
        }
        if spare(path) {
            count(Err(Errno::EBUSY));
            continue;
        }
        if entry.file_type() == CpioType::Directory {
            directories.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
            directories.push(path);
        } else {
            count(ns.unlink(ctx, Some(&ctx.root), path));
        }
    }
    for path in directories.iter().rev() {
        count(ns.rmdir(ctx, Some(&ctx.root), path));
    }
    Ok(done)
}

/// The name relative to the root: `./a/b/` becomes `a/b`, and `.` becomes
/// empty, meaning the root itself.
fn normalise(name: &str) -> &[u8] {
    let mut bytes = name.as_bytes();
    loop {
        if let Some(rest) = bytes.strip_prefix(b"./") {
            bytes = rest;
        } else if let Some(rest) = bytes.strip_prefix(b"/") {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some(rest) = bytes.strip_suffix(b"/") {
        bytes = rest;
    }
    if bytes == b"." { b"" } else { bytes }
}

fn resolve_or_root(ns: &Namespace, ctx: &Context, path: &[u8]) -> crate::Result<crate::Location> {
    if path.is_empty() {
        Ok(ctx.root.clone())
    } else {
        ns.resolve(ctx, Some(&ctx.root), path, false)
    }
}

fn time(entry: &Entry<'_>) -> Timespec {
    Timespec {
        tv_sec: i64::from(entry.mtime),
        tv_nsec: 0,
    }
}

impl<'a> Unpacker<'a> {
    fn new(ns: &'a Namespace, ctx: &'a Context) -> Unpacker<'a> {
        Unpacker {
            ns,
            ctx,
            made: Unpacked::default(),
            links: BTreeMap::new(),
            directory_times: Vec::new(),
            set_aside: Vec::new(),
        }
    }

    /// Make of `entry`, the archive's `index`th, what it is; or count it as left out.
    fn take(
        &mut self,
        index: usize,
        entry: &Entry<'_>,
        rest: &mut Rest<'_>,
    ) -> Result<(), UnpackError> {
        if !entry.is_safe_path() {
            self.made.skipped = self.made.skipped.saturating_add(1);
            return Ok(());
        }
        if is_init_input(entry.name) {
            self.made.init_inputs = self.made.init_inputs.saturating_add(1);
            return Ok(());
        }
        self.entry(entry, rest).map_err(|errno| UnpackError::Entry {
            index,
            name: normalise(entry.name).to_vec(),
            errno,
        })
    }

    /// Every entry is made: the directories get their times.
    fn finish(self) -> Result<(Unpacked, SetAside), UnpackError> {
        for (path, mtime) in self.directory_times.iter().rev() {
            let change = SetAttributes {
                atime: Some(*mtime),
                mtime: Some(*mtime),
                ..SetAttributes::default()
            };
            let failed = |errno| UnpackError::Entry {
                index: usize::MAX,
                name: path.clone(),
                errno,
            };
            let at = resolve_or_root(self.ns, self.ctx, path).map_err(failed)?;
            self.ns.set_attributes(&at, &change).map_err(failed)?;
        }
        Ok((self.made, self.set_aside))
    }

    fn entry(&mut self, entry: &Entry<'_>, rest: &mut Rest<'_>) -> crate::Result<()> {
        let path = normalise(entry.name);
        match entry.file_type() {
            CpioType::Directory => self.directory(entry, path),
            CpioType::Regular => self.regular(entry, path, rest),
            // Longer than any path, or the entry would hold it all.
            CpioType::Symlink if rest.left != 0 => Err(Errno::ENAMETOOLONG),
            CpioType::Symlink => {
                self.remove_existing(path)?;
                self.ns
                    .symlink(self.ctx, Some(&self.ctx.root), path, entry.data)?;
                self.made.symlinks = self.made.symlinks.saturating_add(1);
                self.attributes(entry, path, true)
            }
            CpioType::CharDevice | CpioType::BlockDevice | CpioType::Fifo | CpioType::Socket => {
                self.special(entry, path)
            }
            _ => {
                self.made.skipped = self.made.skipped.saturating_add(1);
                Ok(())
            }
        }
    }

    fn directory(&mut self, entry: &Entry<'_>, path: &[u8]) -> crate::Result<()> {
        if !path.is_empty() {
            match self
                .ns
                .mkdir(self.ctx, Some(&self.ctx.root), path, entry.permissions())
            {
                Ok(()) => self.made.directories = self.made.directories.saturating_add(1),
                Err(Errno::EEXIST) => {
                    let at = resolve_or_root(self.ns, self.ctx, path)?;
                    if at.inode()?.metadata().kind != FileType::Directory {
                        self.remove_existing(path)?;
                        self.ns
                            .mkdir(self.ctx, Some(&self.ctx.root), path, entry.permissions())?;
                        self.made.directories = self.made.directories.saturating_add(1);
                    }
                }
                Err(other) => return Err(other),
            }
        }
        self.attributes(entry, path, false)?;
        self.directory_times.push((path.to_vec(), time(entry)));
        Ok(())
    }

    fn regular(
        &mut self,
        entry: &Entry<'_>,
        path: &[u8],
        rest: &mut Rest<'_>,
    ) -> crate::Result<()> {
        let key = (entry.dev_major, entry.dev_minor, entry.ino);
        if entry.nlink > 1
            && let Some(first) = self.links.get(&key).cloned()
        {
            self.remove_existing(path)?;
            let root = Some(&self.ctx.root);
            self.ns
                .link(self.ctx, (root, &first), false, (root, path))?;
            self.made.hard_links = self.made.hard_links.saturating_add(1);
            if !entry.data.is_empty() {
                self.write(&first, entry.data, rest, false)?;
            }
            return self.attributes(entry, path, true);
        }

        self.remove_existing(path)?;
        self.write(path, entry.data, rest, true)?;
        self.made.files = self.made.files.saturating_add(1);
        if entry.nlink > 1 {
            let _ = self.links.insert(key, path.to_vec());
        }
        self.attributes(entry, path, true)
    }

    fn special(&mut self, entry: &Entry<'_>, path: &[u8]) -> crate::Result<()> {
        let node = match entry.file_type() {
            CpioType::CharDevice => NewNode::Device {
                kind: FileType::CharDevice,
                rdev: makedev(entry.rdev_major, entry.rdev_minor),
            },
            CpioType::BlockDevice => NewNode::Device {
                kind: FileType::BlockDevice,
                rdev: makedev(entry.rdev_major, entry.rdev_minor),
            },
            CpioType::Fifo => NewNode::Fifo,
            _ => NewNode::Socket,
        };
        self.remove_existing(path)?;
        self.ns.mknod(
            self.ctx,
            Some(&self.ctx.root),
            path,
            node,
            entry.permissions(),
        )?;
        self.made.nodes = self.made.nodes.saturating_add(1);
        self.attributes(entry, path, true)
    }

    /// Write `data` and then `rest` to `path`, creating it if `create`.
    fn write(
        &mut self,
        path: &[u8],
        data: &[u8],
        rest: &mut Rest<'_>,
        create: bool,
    ) -> crate::Result<()> {
        let flags = OpenFlags {
            write: true,
            create,
            exclusive: create,
            truncate: !create,
            nofollow: true,
            ..OpenFlags::default()
        };
        let file = self
            .ns
            .open(self.ctx, Some(&self.ctx.root), path, &flags, 0o600)?;
        let mut piece = data;
        loop {
            self.made.bytes = self.made.bytes.saturating_add(piece.len() as u64);
            while !piece.is_empty() {
                let written = file.write(piece)?;
                if written == 0 {
                    return Err(Errno::EIO);
                }
                piece = piece.get(written..).unwrap_or(&[]);
            }
            let Some(next) = rest.next()? else {
                return Ok(());
            };
            piece = next;
        }
    }

    /// Remove whatever `path` names, if anything, so an entry can replace it.
    /// A directory with entries is moved aside instead ([`Self::set_aside`]).
    fn remove_existing(&mut self, path: &[u8]) -> crate::Result<()> {
        let root = Some(&self.ctx.root);
        match self.ns.resolve(self.ctx, root, path, false) {
            Ok(at) if at.inode()?.metadata().kind == FileType::Directory => {
                match self.ns.rmdir(self.ctx, root, path) {
                    Err(Errno::ENOTEMPTY) => self.set_aside(path),
                    done => done,
                }
            }
            Ok(_) => self.ns.unlink(self.ctx, root, path),
            Err(Errno::ENOENT) => Ok(()),
            Err(other) => Err(other),
        }
    }

    /// Move the directory `path`, which has entries, to the first free name
    /// of `path` with [`SET_ASIDE`], then `.1` to `.9`, never over anything;
    /// `EEXIST` when all ten are taken.
    fn set_aside(&mut self, path: &[u8]) -> crate::Result<()> {
        let root = Some(&self.ctx.root);
        for n in 0..10u8 {
            let mut aside = path.to_vec();
            aside.extend_from_slice(SET_ASIDE);
            if n > 0 {
                aside.extend_from_slice(&[b'.', b'0' + n]);
            }
            match self.ns.rename(
                self.ctx,
                (root, path),
                (root, &aside),
                RenameMode::NoReplace,
            ) {
                Ok(()) => {
                    self.made.set_aside = self.made.set_aside.saturating_add(1);
                    self.set_aside.push((path.to_vec(), aside));
                    return Ok(());
                }
                Err(Errno::EEXIST) => {}
                Err(other) => return Err(other),
            }
        }
        Err(Errno::EEXIST)
    }

    fn attributes(&self, entry: &Entry<'_>, path: &[u8], with_time: bool) -> crate::Result<()> {
        let at = resolve_or_root(self.ns, self.ctx, path)?;
        let stamp = with_time.then(|| time(entry));
        let change = SetAttributes {
            permissions: (entry.file_type() != CpioType::Symlink).then(|| entry.permissions()),
            uid: Some(entry.uid),
            gid: Some(entry.gid),
            atime: stamp,
            mtime: stamp,
        };
        self.ns.set_attributes(&at, &change)
    }
}
