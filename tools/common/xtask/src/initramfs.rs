//! The initramfs: a cpio "newc" archive the loader hands the kernel.
//!
//! Written here rather than by `cpio` or `bsdcpio` for the reason `fat.rs`
//! writes FAT32: one fewer host tool, and an archive that is the same bytes on
//! every machine, because every timestamp, inode number and owner below is a
//! constant, or made from the archive's own names, rather than something read
//! off the build host's filesystem.
//!
//! # What is in it
//!
//! The directories a Linux userland expects to find — `/bin`, `/dev`, `/etc`,
//! `/proc`, `/tmp` — and a few files the kernel's stage 8 self-check reads back
//! through the VFS: a marker with known contents, a hard link to it and a
//! symbolic link to it. Each is a shape the unpacker has to get right, placed
//! where a check that the unpack happened can find it.
//!
//! Given a program — `test-vfs`, or `build` and `run` with `--init` or
//! `FERRIX_INIT` — the archive also carries it at `/bin/busybox`, zinc at
//! `/bin/zinc` and uutils/coreutils at `/bin/coreutils`, and a link in `/bin`
//! for every name each of them owns: `sh` is zinc's, the hundred names in
//! [`UTILITIES`] are uutils', and busybox gets the rest of [`APPLETS`].
//! Beside zinc it carries oh-my-zsh, at [`omz::DIRECTORY`] with the
//! `/etc/zshrc` that sources it and zsh's function tree at
//! [`omz::FUNCTIONS`], so the shell comes up configured.
//! Without a program it is the same bytes it was before programs could be
//! added.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{Error, Result};
use crate::{native, omz, ports};

/// Every file's and link's timestamp in the archive: 2026-01-01 00:00:00
/// UTC, the same instant `fat.rs` stamps the boot image with. A directory's
/// is this moved on by its names ([`directory_time`]).
pub(crate) const FIXED_MTIME: u32 = 1_767_225_600;

/// How far past [`FIXED_MTIME`] a directory's time may lie: 2^24 s, about
/// 194 days.
const DIRECTORY_TIME_SPAN: u32 = 1 << 24;

/// Where `c_mtime` lies in a newc header: after the magic and five fields of
/// eight hex digits (ino, mode, uid, gid, nlink).
const MTIME_AT: usize = 6 + 5 * 8;

/// Where the marker is unpacked, relative to the root.
pub(crate) const MARKER_PATH: &str = "etc/ferrix/initramfs";

/// The marker's contents. The kernel's self-check compares them byte for byte,
/// and the Linux personality's `fs/check.rs` carries the same string.
pub(crate) const MARKER: &[u8] =
    b"unpacked by the kernel from a cpio archive the loader handed it\n";

/// The magic of a plain newc header.
const MAGIC: &[u8] = b"070701";

/// The owner of everything in the archive but a user's own home directory:
/// uid and gid zero, as an archive built on any host must be.
const ROOT: (u32, u32) = (0, 0);

/// The user the image carries beside root, for `test-vfs` to become.
pub(crate) const USER: (u32, u32) = (1000, 1000);

/// `c_mode` type bits.
const S_IFDIR: u32 = 0o040_000;
const S_IFREG: u32 = 0o100_000;
const S_IFLNK: u32 = 0o120_000;

/// A newc archive being written.
struct Newc {
    bytes: Vec<u8>,
    next_ino: u32,
    /// Each directory an entry so far lies beneath, with the first such
    /// entry: what [`Newc::entry`] refuses to put a file or a link over.
    filled: BTreeMap<String, String>,
    /// Every name so far, for the directories' times.
    names: Vec<String>,
    /// Each directory entry's name and where its `c_mtime` lies in `bytes`,
    /// which [`Newc::finish`] fills in.
    directories: Vec<(String, usize)>,
}

impl Newc {
    fn new() -> Newc {
        Newc {
            bytes: Vec::new(),
            next_ino: 1,
            filled: BTreeMap::new(),
            names: Vec::new(),
            directories: Vec::new(),
        }
    }

    /// Refuse a file or a link named as a directory that earlier entries
    /// already put something in. The kernel's unpacker replaces an existing
    /// name by removing it first, and a directory with entries in it cannot
    /// be removed, so the boot would stop at the root filesystem with
    /// `ENOTEMPTY` (FX-0801). Found 2026-10-12: `run-compositor --wine` linked
    /// `etc/fonts` over foot's `etc/fonts/fonts.conf`.
    fn refuse_over_filled(&mut self, name: &str, mode: u32) -> Result<()> {
        if mode & 0o170_000 != S_IFDIR
            && let Some(inside) = self.filled.get(name)
        {
            return Err(Error::new(format!(
                "the archive puts a file or a link at {name}, where it already made a \
                 directory with {inside} in it: the kernel cannot unpack that (ENOTEMPTY)"
            )));
        }
        let mut at = name;
        while let Some((parent, _)) = at.rsplit_once('/') {
            let _ = self
                .filled
                .entry(parent.to_owned())
                .or_insert_with(|| name.to_owned());
            at = parent;
        }
        Ok(())
    }

    fn pad(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    fn entry(
        &mut self,
        name: &str,
        mode: u32,
        ino: u32,
        nlink: u32,
        (uid, gid): (u32, u32),
        data: &[u8],
    ) -> Result<()> {
        if name != "TRAILER!!!" {
            self.refuse_over_filled(name, mode)?;
            self.names.push(name.to_owned());
            if mode & 0o170_000 == S_IFDIR {
                self.directories
                    .push((name.to_owned(), self.bytes.len() + MTIME_AT));
            }
        }
        let size = u32::try_from(data.len())
            .map_err(|_| Error::new(format!("{name} is too large for a newc entry")))?;
        let name_size = u32::try_from(name.len() + 1)
            .map_err(|_| Error::new(format!("{name} is too long for a newc entry")))?;
        // ino, mode, uid, gid, nlink, mtime, filesize, devmajor, devminor,
        // rdevmajor, rdevminor, namesize, check.
        let fields = [
            ino,
            mode,
            uid,
            gid,
            nlink,
            FIXED_MTIME,
            size,
            0,
            0,
            0,
            0,
            name_size,
            0,
        ];
        self.bytes.extend_from_slice(MAGIC);
        for field in fields {
            self.bytes
                .extend_from_slice(format!("{field:08X}").as_bytes());
        }
        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes.push(0);
        self.pad();
        self.bytes.extend_from_slice(data);
        self.pad();
        Ok(())
    }

    fn ino(&mut self) -> u32 {
        let ino = self.next_ino;
        self.next_ino += 1;
        ino
    }

    fn directory(&mut self, name: &str, permissions: u32) -> Result<()> {
        self.directory_owned(name, permissions, ROOT)
    }

    /// A directory belonging to `owner`: a user's home, which has to be the
    /// user's or they cannot write in it.
    fn directory_owned(&mut self, name: &str, permissions: u32, owner: (u32, u32)) -> Result<()> {
        let ino = self.ino();
        self.entry(name, S_IFDIR | permissions, ino, 2, owner, &[])
    }

    fn file(&mut self, name: &str, permissions: u32, data: &[u8]) -> Result<()> {
        let ino = self.ino();
        self.entry(name, S_IFREG | permissions, ino, 1, ROOT, data)
    }

    fn symlink(&mut self, name: &str, target: &str) -> Result<()> {
        let ino = self.ino();
        self.entry(name, S_IFLNK | 0o777, ino, 1, ROOT, target.as_bytes())
    }

    /// One file with several names. newc repeats the inode number on each and
    /// carries the data on the last, which is what GNU cpio writes and what an
    /// unpacker has to cope with.
    fn hard_linked(&mut self, names: &[&str], permissions: u32, data: &[u8]) -> Result<()> {
        let ino = self.ino();
        let nlink = u32::try_from(names.len()).map_err(|_| Error::new("too many hard links"))?;
        for (at, name) in names.iter().enumerate() {
            let body = if at + 1 == names.len() { data } else { &[] };
            self.entry(name, S_IFREG | permissions, ino, nlink, ROOT, body)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        self.stamp_directories();
        self.entry("TRAILER!!!", 0, 0, 1, ROOT, &[])?;
        Ok(self.bytes)
    }

    /// Give each directory entry the time [`directory_time`] makes of the
    /// names directly in it.
    fn stamp_directories(&mut self) {
        let mut inside: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for name in &self.names {
            let parent = name.rsplit_once('/').map_or("", |(parent, _)| parent);
            inside.entry(parent).or_default().push(name);
        }
        let stamps: Vec<(usize, u32)> = self
            .directories
            .iter()
            .map(|(name, at)| {
                let mut names = inside.get(name.as_str()).cloned().unwrap_or_default();
                names.sort_unstable();
                names.dedup();
                (*at, directory_time(&names))
            })
            .collect();
        for (at, time) in stamps {
            // Every offset is inside a header [`Newc::entry`] wrote.
            if let Some(field) = self.bytes.get_mut(at..at + 8) {
                field.copy_from_slice(format!("{time:08X}").as_bytes());
            }
        }
    }
}

/// A directory's time: [`FIXED_MTIME`] moved on by an FNV-1a hash of the
/// names directly in it, sorted.
///
/// The same names give the same time, so the archive stays the same bytes
/// on every machine. Other names give another time, as a directory's mtime
/// moves on Linux when an entry is added, removed or renamed. That is what
/// fontconfig keys its caches on: the kernel unpacks the archive over a
/// disk's `/` at every boot (the Linux personality's `fs/root_disk.rs`), and with one
/// fixed time a `/usr/share/fonts` whose fonts changed kept the time of the
/// one before, so a cache in `/var/cache/fontconfig` from an older image went
/// on saying it held no fonts. Steam's browser then found none at all and
/// every renderer crashed (the N150 box, 2026-10-30).
fn directory_time(names: &[&str]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for name in names {
        for &byte in name.as_bytes().iter().chain(&[0]) {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
    }
    FIXED_MTIME + hash % DIRECTORY_TIME_SPAN
}

/// An archive of `directories` and then `files`, each a path, its
/// permission bits and its bytes: for a guest that is not Ferrix, such as the
/// stock Linux kernel the seam's measurement compares against
/// (`crate::seam`).
///
/// # Errors
///
/// A name or a file too large for a newc entry.
pub(crate) fn plain(directories: &[&str], files: &[(&str, u32, &[u8])]) -> Result<Vec<u8>> {
    let mut archive = Newc::new();
    for directory in directories {
        archive.directory(directory, 0o755)?;
    }
    for (name, permissions, data) in files {
        archive.file(name, *permissions, data)?;
    }
    archive.finish()
}

/// An archive of `entries`: a package (`crate::apps`). Every directory an
/// entry is in comes first, in name order, then the files and links in the
/// order given.
///
/// # Errors
///
/// A name or a file too large for a newc entry.
pub(crate) fn package(entries: &[ports::File]) -> Result<Vec<u8>> {
    let mut directories: Vec<&str> = Vec::new();
    for entry in entries {
        if entry.content == ports::Content::Directory {
            directories.push(&entry.path);
        }
        let mut at = entry.path.as_str();
        while let Some((parent, _)) = at.rsplit_once('/') {
            directories.push(parent);
            at = parent;
        }
    }
    directories.sort_unstable();
    directories.dedup();
    let mut archive = Newc::new();
    for directory in directories {
        archive.directory(directory, 0o755)?;
    }
    for entry in entries {
        match &entry.content {
            ports::Content::Bytes(data) => archive.file(&entry.path, entry.mode, data)?,
            ports::Content::Link(target) => archive.symlink(&entry.path, target)?,
            ports::Content::Directory => {}
        }
    }
    archive.finish()
}

/// Where an image carries pid 1's inputs: the kernel reads them from the
/// archive and nothing unpacks them (`src/kernel/core/init.rs`,
/// `src/lib/fs/common/vfs/src/initramfs.rs`).
pub(crate) const INIT_DIRECTORY: &str = ".ferrix/init";

/// `archive` with pid 1's inputs added under [`INIT_DIRECTORY`]: each of
/// `inputs` is a name there (`program`, `script` or `commands`) and its
/// bytes. Every entry of `archive` stays as it was; the directories and the
/// files are appended before the trailer, each file with one link.
///
/// # Errors
///
/// An archive that does not parse, or one that carries the directory already.
pub(crate) fn with_init_inputs(archive: &[u8], inputs: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut out = Newc::new();
    let mut last_ino = 0;
    for entry in ferrix_cpio::Archive::new(archive).entries() {
        let entry = entry.map_err(|error| Error::new(format!("reading the archive: {error:?}")))?;
        if entry.name.trim_start_matches("./").starts_with(".ferrix") {
            return Err(Error::new(format!(
                "the initramfs carries {} already, where pid 1's inputs go",
                entry.name
            )));
        }
        last_ino = last_ino.max(entry.ino);
        out.entry(
            entry.name,
            entry.mode,
            entry.ino,
            entry.nlink,
            (entry.uid, entry.gid),
            entry.data,
        )?;
    }
    if inputs.is_empty() {
        return out.finish();
    }
    out.entry(".ferrix", 0o040_755, last_ino + 1, 2, (0, 0), b"")?;
    out.entry(INIT_DIRECTORY, 0o040_755, last_ino + 2, 2, (0, 0), b"")?;
    for (offset, (name, data)) in (3..).zip(inputs) {
        out.entry(
            &format!("{INIT_DIRECTORY}/{name}"),
            0o100_644,
            last_ino + offset,
            1,
            (0, 0),
            data,
        )?;
    }
    out.finish()
}

/// Pid 1's inputs as `archive` carries them, by name under
/// [`INIT_DIRECTORY`].
///
/// # Errors
///
/// An archive that does not parse.
pub(crate) fn init_inputs(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let prefix = format!("{INIT_DIRECTORY}/");
    let mut found = Vec::new();
    for entry in ferrix_cpio::Archive::new(archive).entries() {
        let entry = entry.map_err(|error| Error::new(format!("reading the archive: {error:?}")))?;
        if let Some(name) = entry.name.trim_start_matches("./").strip_prefix(&prefix) {
            found.push((name.to_owned(), entry.data.to_vec()));
        }
    }
    Ok(found)
}

/// `archive` again, with each regular file's contents replaced where `change`
/// returns new ones, and every other entry and header field as it was.
///
/// For what a card is given that an image is not -- its programs without
/// their symbols, which `flash` strips -- after the archive is built, so that
/// [`build`] and every image stay the bytes they are. A hard link's names
/// are left alone: only the entry carrying the data has any to change.
///
/// # Errors
///
/// An archive that does not parse, or what `change` returned.
pub(crate) fn with_files_changed(
    archive: &[u8],
    mut change: impl FnMut(&str, &[u8]) -> Result<Option<Vec<u8>>>,
) -> Result<Vec<u8>> {
    let mut out = Newc::new();
    for entry in ferrix_cpio::Archive::new(archive).entries() {
        let entry = entry.map_err(|error| Error::new(format!("reading the archive: {error:?}")))?;
        let changed = if entry.mode & 0o170_000 == S_IFREG && !entry.data.is_empty() {
            change(entry.name, entry.data)?
        } else {
            None
        };
        out.entry(
            entry.name,
            entry.mode,
            entry.ino,
            entry.nlink,
            (entry.uid, entry.gid),
            changed.as_deref().unwrap_or(entry.data),
        )?;
    }
    out.finish()
}

/// The file behind the programs Linux starts none of, whose contents end a page
/// (`src/kernel/core/boot_authority.rs`, and the partition manager's `asking.rs`).
pub(crate) const NATIVE_END: &str = "sbin/.native-end";

/// What [`NATIVE_END`] begins with: whether the archive was built with a [`DESCRIPTION`]. The
/// kernel holds the two against each other, since a changed byte in a file's name or mode
/// leaves an archive that reads whole and lacks the file (ledger 12888, D1).
const DESCRIBED: u8 = b'd';
/// See [`DESCRIBED`].
const UNDESCRIBED: u8 = b'n';
/// The partitions description.
const DESCRIPTION: &str = "etc/ferrix/partitions";
/// The native init, and the Linux it starts.
const NINIT: &str = "sbin/ninit";
/// See [`NINIT`].
const LINUXD: &str = "sbin/linuxd";

/// Whether `name` is a program only the kernel or the manager starts: no Linux program runs
/// one. `MANIFEST` is linuxd's to read.
fn is_native(name: &str) -> bool {
    const PROGRAMS: [&str; 8] = [
        "btrfsd",
        "devmgr",
        "linuxd",
        "netd",
        "ninit",
        "partmgr",
        "restricted-check",
        "tpmd",
    ];
    let below = |directory: &str| {
        name.strip_prefix(directory)
            .and_then(|rest| rest.strip_prefix('/'))
    };
    below(native::DIRECTORY).is_some_and(|program| PROGRAMS.contains(&program))
        || below(native::DRIVERS).is_some_and(|driver| driver != native::MANIFEST)
}

/// `archive`, when it carries linuxd, with the programs of [`is_native`] before everything
/// else and [`NATIVE_END`] behind them: what follows that file begins a page and is an
/// archive of its own, so the kernel hands linuxd its pages and knows none of their names.
/// Their directories go before them too, for who unpacks the whole. An archive ordered
/// already is ordered anew: the last thing done to one, after whatever changes a size.
///
/// Where `ninit` starts linuxd (`docs/microkernel/NINIT.md` §3.7), linuxd's image is among
/// what follows: a root kept in memory is given that part alone, and `ninit` reads it there.
///
/// # Errors
///
/// An archive that does not parse, or whose description names a `ninit` it has not.
pub(crate) fn natives_first(archive: &[u8]) -> Result<Vec<u8>> {
    const PAGE: usize = 4096;
    let mut entries = Vec::new();
    for entry in ferrix_cpio::Archive::new(archive).entries() {
        entries.push(entry.map_err(|error| Error::new(format!("reading the archive: {error:?}")))?);
    }
    if let Some(end) = entries.iter().position(|entry| entry.name == NATIVE_END) {
        // The directories before it are among what follows as well.
        let rest = entries.split_off(end + 1);
        entries.retain(|entry| is_native(entry.name));
        entries.extend(rest);
    }
    let started = entries.iter().any(|entry| entry.name == NINIT);
    let names_it = |entry: &ferrix_cpio::Entry<'_>| {
        entry.name == DESCRIPTION
            && entry
                .data
                .windows(NINIT.len())
                .any(|at| at == NINIT.as_bytes())
    };
    if !started && entries.iter().any(names_it) {
        return Err(Error::new(format!(
            "the description names {NINIT}, and the archive has none"
        )));
    }
    let first = |name: &str| is_native(name) && !(started && name == LINUXD);
    if !entries.iter().any(|entry| entry.name == LINUXD) {
        return Ok(archive.to_vec());
    }
    let mut out = Newc::new();
    let put = |out: &mut Newc, entry: &ferrix_cpio::Entry<'_>| {
        out.entry(
            entry.name,
            entry.mode,
            entry.ino,
            entry.nlink,
            (entry.uid, entry.gid),
            entry.data,
        )
    };
    let holds_one = |name: &str| {
        entries
            .iter()
            .any(|entry| first(entry.name) && entry.name.starts_with(&format!("{name}/")))
    };
    let directories = entries.iter().filter(|entry| holds_one(entry.name));
    let programs = entries.iter().filter(|entry| first(entry.name));
    for entry in directories.chain(programs) {
        put(&mut out, entry)?;
    }
    // Its header and name, then what it says and as many zeros as end the page.
    let head = (out.bytes.len() + 110 + NATIVE_END.len() + 1).next_multiple_of(4);
    let described = entries.iter().any(|entry| entry.name == DESCRIPTION);
    let mut says = vec![if described { DESCRIBED } else { UNDESCRIBED }];
    says.resize((head + 1).next_multiple_of(PAGE) - head, 0);
    let ino = entries.iter().map(|entry| entry.ino).max().unwrap_or(0) + 1;
    out.entry(NATIVE_END, 0o100_444, ino, 1, (0, 0), &says)?;
    if !out.bytes.len().is_multiple_of(PAGE) {
        return Err(Error::new(
            "what follows the native programs begins no page",
        ));
    }
    for entry in entries.iter().filter(|entry| !first(entry.name)) {
        put(&mut out, entry)?;
    }
    out.finish()
}

/// The entries of `archive` whose name `keep` answers for, in its order, as
/// an archive of their own.
///
/// # Errors
///
/// An archive that does not parse.
pub(crate) fn with_entries_kept(archive: &[u8], keep: impl Fn(&str) -> bool) -> Result<Vec<u8>> {
    let mut out = Newc::new();
    for entry in ferrix_cpio::Archive::new(archive).entries() {
        let entry = entry.map_err(|error| Error::new(format!("reading the archive: {error:?}")))?;
        if keep(entry.name) {
            out.entry(
                entry.name,
                entry.mode,
                entry.ino,
                entry.nlink,
                (entry.uid, entry.gid),
                entry.data,
            )?;
        }
    }
    out.finish()
}

/// Where a program given with `--init` goes, relative to the root.
pub(crate) const PROGRAM_PATH: &str = "bin/busybox";

/// Every applet a busybox 1.37 may provide, each linked in `/bin` beside the
/// program: the union of `busybox --list` from Ubuntu's build and from Alpine's
/// `busybox-static`, less `busybox` itself, whose name the program already has.
///
/// Written out rather than asked of the program, because the program is built
/// for the target and this runs on the host. A link to an applet a given
/// binary lacks costs one directory entry, and running it prints `applet not
/// found`. The kernel starts a program by `argv[0]` and needs none of them;
/// they are there so that the shell's `PATH=/bin` finds a command where a
/// person types it, and so that `cargo xtask test-vfs` can name its programs.
/// Sorted, so that a name is added in one obvious place.
#[rustfmt::skip]
pub(crate) const APPLETS: &[&str] = &[
    "[", "[[", "acpid", "add-shell", "addgroup", "adduser", "adjtimex", "ar", "arch",
    "arp", "arping", "ascii", "ash", "awk", "base64", "basename", "bbconfig", "bc",
    "beep", "blkdiscard", "blkid", "blockdev", "brctl", "bunzip2", "bzcat", "bzip2",
    "cal", "cat", "chattr", "chgrp", "chmod", "chown", "chpasswd", "chroot", "chvt",
    "cksum", "clear", "cmp", "comm", "cp", "cpio", "crc32", "crond", "crontab",
    "cryptpw", "cttyhack", "cut", "date", "dc", "dd", "deallocvt", "delgroup",
    "deluser", "depmod", "devmem", "df", "diff", "dirname", "dmesg", "dnsdomainname",
    "dos2unix", "dpkg", "dpkg-deb", "du", "dumpkmap", "dumpleases", "echo", "ed",
    "egrep", "eject", "env", "ether-wake", "expand", "expr", "factor", "fallocate",
    "false", "fatattr", "fbset", "fbsplash", "fdflush", "fdisk", "fgrep", "find",
    "findfs", "flock", "fold", "free", "freeramdisk", "fsck", "fsfreeze", "fstrim",
    "fsync", "ftpget", "ftpput", "fuser", "getfattr", "getopt", "getty", "grep",
    "groups", "gunzip", "gzip", "halt", "hd", "head", "hexdump", "hostid", "hostname",
    "httpd", "hwclock", "i2cdetect", "i2cdump", "i2cget", "i2cset", "i2ctransfer", "id",
    "ifconfig", "ifdown", "ifenslave", "ifup", "init", "inotifyd", "insmod", "install",
    "ionice", "iostat", "ip", "ipaddr", "ipcalc", "ipcrm", "ipcs", "iplink", "ipneigh",
    "iproute", "iprule", "iptunnel", "kbd_mode", "kill", "killall", "killall5", "klogd",
    "last", "less", "link", "linux32", "linux64", "linuxrc", "ln", "loadfont",
    "loadkmap", "logger", "login", "logname", "logread", "losetup", "ls", "lsattr",
    "lsmod", "lsof", "lsscsi", "lsusb", "lzcat", "lzma", "lzop", "lzopcat", "makemime",
    "md5sum", "mdev", "mesg", "microcom", "mim", "mkdir", "mkdosfs", "mke2fs", "mkfifo",
    "mkfs.vfat", "mknod", "mkpasswd", "mkswap", "mktemp", "modinfo", "modprobe", "more",
    "mount", "mountpoint", "mpstat", "mt", "mv", "nameif", "nanddump", "nandwrite",
    "nbd-client", "nc", "netstat", "nice", "nl", "nmeter", "nohup", "nologin", "nproc",
    "nsenter", "nslookup", "ntpd", "nuke", "od", "openvt", "partprobe", "passwd",
    "paste", "patch", "pgrep", "pidof", "ping", "ping6", "pipe_progress", "pivot_root",
    "pkill", "pmap", "poweroff", "printenv", "printf", "ps", "pscan", "pstree", "pwd",
    "pwdx", "raidautorun", "rdate", "rdev", "readahead", "readlink", "realpath",
    "reboot", "reformime", "remove-shell", "renice", "reset", "resize", "resume", "rev",
    "rfkill", "rm", "rmdir", "rmmod", "route", "rpm", "rpm2cpio", "run-init",
    "run-parts", "sed", "sendmail", "seq", "setconsole", "setfont", "setkeycodes",
    "setlogcons", "setpriv", "setserial", "setsid", "sh", "sha1sum", "sha256sum",
    "sha3sum", "sha512sum", "showkey", "shred", "shuf", "slattach", "sleep", "sort",
    "split", "ssl_client", "start-stop-daemon", "stat", "static-sh", "strings", "stty",
    "su", "sulogin", "sum", "svc", "svok", "swapoff", "swapon", "switch_root", "sync",
    "sysctl", "syslogd", "tac", "tail", "tar", "taskset", "tc", "tee", "telnet",
    "telnetd", "test", "tftp", "time", "timeout", "top", "touch", "tr", "traceroute",
    "traceroute6", "tree", "true", "truncate", "ts", "tty", "ttysize", "tunctl",
    "ubirename", "udhcpc", "udhcpc6", "udhcpd", "uevent", "umount", "uname",
    "uncompress", "unexpand", "uniq", "unix2dos", "unlink", "unlzma", "unlzop",
    "unshare", "unxz", "unzip", "uptime", "usleep", "uudecode", "uuencode", "vconfig",
    "vi", "vlock", "volname", "w", "watch", "watchdog", "wc", "wget", "which", "who",
    "whoami", "whois", "xargs", "xxd", "xz", "xzcat", "yes", "zcat", "zcip",
];

/// One program the uutils family installs, and the names it answers to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Binary {
    /// Its own name, which is also where it goes: `bin/<name>`.
    pub(crate) name: &'static str,
    /// The other names linked to it in `/bin`. Empty for a program that
    /// answers only to its own, as findutils' four do.
    pub(crate) links: &'static [&'static str],
}

/// The family, as `src/user/system/linux/ferrousli/tools/uutils/` builds it.
///
/// Three projects and six programs. coreutils and diffutils are multicall
/// binaries, which pick their utility from `argv[0]`; findutils builds one
/// program per utility instead, so each answers only to its own name.
pub(crate) const FAMILY: &[Binary] = &[
    Binary {
        name: "coreutils",
        links: UTILITIES,
    },
    Binary {
        name: "diffutils",
        links: &["diff", "cmp"],
    },
    Binary {
        name: "find",
        links: &[],
    },
    Binary {
        name: "xargs",
        links: &[],
    },
    Binary {
        name: "locate",
        links: &[],
    },
    Binary {
        name: "updatedb",
        links: &[],
    },
];

/// The directory its utility names are linked in: `/bin`, which is `PATH`.
///
/// It was `/usr/bin` for one slice, so that uutils could be in the image
/// without any gate running it by accident. Now a name uutils provides is
/// uutils': `ls`, `cat`, `cp` and the hundred others are the Rust
/// implementations, and busybox keeps only the names uutils has not got --
/// `sysctl`, `fdisk`, `top`, `su`, the networking, and the rest of the list
/// in `docs/UUTILS.md` §5.
pub(crate) const UUTILS_DIR: &str = "bin";

/// Every utility uutils/coreutils 0.9.0 provides, each linked in
/// [`UUTILS_DIR`] beside the program: `coreutils --list`, as the binary this
/// tree pins prints it.
///
/// Written out rather than asked of the program, for the reason [`APPLETS`]
/// is: the program is built for the target and this runs on the host, which
/// may be Windows. A link to a utility a given binary lacks costs one
/// directory entry.
#[rustfmt::skip]
pub(crate) const UTILITIES: &[&str] = &[
    "[", "arch", "b2sum", "base32", "base64", "basename", "basenc", "cat",
    "chgrp", "chmod", "chown", "chroot", "cksum", "comm", "cp", "csplit",
    "cut", "date", "dd", "df", "dir", "dircolors", "dirname", "du", "echo",
    "env", "expand", "expr", "factor", "false", "fmt", "fold", "groups",
    "head", "hostid", "hostname", "id", "install", "join", "kill", "link",
    "ln", "logname", "ls", "md5sum", "mkdir", "mkfifo", "mknod", "mktemp",
    "more", "mv", "nice", "nl", "nohup", "nproc", "numfmt", "od", "paste",
    "pathchk", "pinky", "pr", "printenv", "printf", "ptx", "pwd",
    "readlink", "realpath", "rm", "rmdir", "seq", "sha1sum", "sha224sum",
    "sha256sum", "sha384sum", "sha512sum", "shred", "shuf", "sleep", "sort",
    "split", "stat", "stty", "sum", "sync", "tac", "tail", "tee", "test",
    "timeout", "touch", "tr", "true", "truncate", "tsort", "tty", "uname",
    "unexpand", "uniq", "unlink", "uptime", "users", "vdir", "wc", "who",
    "whoami", "yes",
];

/// Where zinc, the zsh-compatible shell, goes beside a program.
pub(crate) const ZINC_PATH: &str = "bin/zinc";

/// The names zinc owns in `/bin` when it is in the image, and busybox
/// therefore does not get a link for.
///
/// `sh` is the one that matters: it is what every script in the image and in
/// `cargo xtask test-vfs` is run by, so this line is what makes zinc the
/// shell rather than a program sitting beside busybox. `zsh` is zinc's own
/// name, which busybox never answers to.
///
/// Not `ash` or `static-sh`: those are busybox's own names for its own shell,
/// and a person who asks for busybox's shell by name should get it.
pub(crate) const ZINC_NAMES: &[&str] = &["sh", "zsh"];

/// Where busybox's `udhcpc` looks for the script it runs as a lease changes.
const UDHCPC_SCRIPT_PATH: &str = "usr/share/udhcpc/default.script";

/// That script: `udhcpc` runs it with `deconfig` before it asks, and with
/// `bound` or `renew` and the lease in its environment -- `ip`, `mask` as a
/// prefix length, `router` and `dns` as lists -- once it has one. Written for
/// `ip`, which is how every other part of this image configures a network, and
/// after busybox's own `examples/udhcp/simple.script`.
const UDHCPC_SCRIPT: &[u8] = b"\
#!/bin/sh
# Written by cargo xtask: apply what udhcpc was given to the interface.
case \"$1\" in
deconfig)
\tip link set \"$interface\" up
\tfor old in $(ip -o -4 addr show dev \"$interface\" | sed -n 's/.* inet \\([^ ]*\\).*/\\1/p'); do
\t\tip addr del \"$old\" dev \"$interface\"
\tdone
\t;;
bound|renew)
\tip addr add \"$ip/${mask:-24}\" dev \"$interface\" 2>/dev/null
\tif [ -n \"$router\" ]; then
\t\tip route del default dev \"$interface\" 2>/dev/null
\t\tfor gateway in $router; do
\t\t\tip route add default via \"$gateway\" dev \"$interface\" && break
\t\tdone
\tfi
\tif [ -n \"$dns\" ]; then
\t\t: > /etc/resolv.conf
\t\tfor server in $dns; do
\t\t\techo \"nameserver $server\" >> /etc/resolv.conf
\t\tdone
\tfi
\techo \"$interface: $ip/${mask:-24} by DHCP, router ${router:-none}, DNS ${dns:-none}\"
\t;;
esac
";

/// `/etc/fstab`: the two btrfs volumes the kernel mounts itself, when their
/// disks are there. The device is written as `/proc/mounts` writes it; a
/// reader that finds a mount point here that is not mounted skips it.
const FSTAB: &[u8] = b"\
# Written by cargo xtask. Ferrix mounts these itself, from the kernel's
# command line, and nothing mounts from this file: it says what they are.
# <device> <mount point> <type> <options> <dump> <pass>
btrfs / btrfs rw 0 0
btrfs /data btrfs rw 0 0
";

/// `/etc/profile`, which the kernel's interactive shell reads through `ENV`.
///
/// Configures `eth0` by DHCP, as a distribution's network setup would:
/// Ferrix's own `dhcpc` (`crate::dhcp`) where the image carries it, which
/// applies the address, the route and the resolvers itself; busybox's
/// `udhcpc` and [`UDHCPC_SCRIPT`] where it does not. Only when there is an
/// `eth0` and it has no IPv4 address, so a boot without `--net` is quiet, a
/// nested `sh -i` changes nothing, and neither does an interface somebody
/// configured by hand first. The client's progress lines go to its standard
/// error and are dropped; its one line says what was configured, and a
/// failure says so too.
const PROFILE: &str = "\
# Written by cargo xtask: configure eth0 by DHCP, once.
if ip link show eth0 >/dev/null 2>&1 && ! ip -o addr show eth0 | grep -q ' inet '; then
\tif [ -x /bin/dhcpc ]; then
\t\tdhcpc -i eth0 -n -q -t 5 -T 2 2>/dev/null || echo 'eth0: no DHCP lease'
\telse
\t\tudhcpc -i eth0 -n -q -t 5 -T 2 2>/dev/null || echo 'eth0: no DHCP lease'
\tfi
\t[ -x /etc/ferrix/online ] && /etc/ferrix/online
fi
";

/// The client in [`PROFILE`] that ends with its lease.
const LEASE_ONCE: &str = "dhcpc -i eth0 -n -q -t 5 -T 2 2>/dev/null || echo 'eth0: no DHCP lease'";

/// The same in an image that gives a native service a port: the client stays to renew the
/// lease `netd` follows (`crate::dhcp::hold_the_lease`), and asks on where there is none yet;
/// and so does the one for IPv6, which nobody waits for, since most networks have none;
/// the shell waits for the address no longer than the other's five tries.
const LEASE_HELD: &str = "\
{ dhcpc -i eth0 -t 5 -T 2 2>/dev/null & }
\t\t{ dhcpc -6 -i eth0 2>/dev/null & }
\t\ttries=10
\t\tuntil ip -o addr show eth0 | grep -q ' inet ' || [ $tries = 0 ]; do
\t\t\tsleep 1; tries=$((tries - 1))
\t\tdone";

/// `/etc/profile` for an image of `ports`: [`PROFILE`], whose client holds its lease where a
/// native service has a port.
///
/// # Errors
///
/// Such an image without `dhcpc`: busybox's client is not run to stay.
fn profile(ports: &[ports::File]) -> Result<String> {
    if !holds_a_net_link(ports) {
        return Ok(PROFILE.to_owned());
    }
    if !ports.iter().any(|file| file.path == crate::dhcp::PROGRAM) {
        return Err(Error::new(
            "this image gives a native service a port and has no dhcpc to hold its lease",
        ));
    }
    Ok(PROFILE.replacen(LEASE_ONCE, LEASE_HELD, 1))
}

/// The names linked to the family program called `name`, or none if the
/// family has no such program.
fn links_of(name: &str) -> &'static [&'static str] {
    FAMILY
        .iter()
        .find(|binary| binary.name == name)
        .map_or(&[], |binary| binary.links)
}

/// Whether `applet` is a name one of the carried family programs owns, and so
/// one busybox does not get a link for.
///
/// A program that is not carried owns nothing: an image for an architecture
/// the family is not built for still has busybox's `ls`.
fn owned_by_family(carried: &[(&str, Vec<u8>)], applet: &str) -> bool {
    carried
        .iter()
        .any(|(name, _)| *name == applet || links_of(name).contains(&applet))
}

/// The archive every image carries: the tree's native programs in `/sbin`,
/// and `program` at `/bin/busybox` when one is given, with `zinc` at
/// `/bin/zinc` and `/bin/zsh` beside it when that is given too, and the
/// installed `ports` at their own paths.
pub(crate) fn build(
    program: Option<&Path>,
    natives: &[native::Built],
    zinc: Option<&[u8]>,
    ports: &[ports::File],
) -> Result<Vec<u8>> {
    let program = program
        .map(|path| {
            std::fs::read(path)
                .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))
        })
        .transpose()?;
    build_with_shell(program.as_deref(), natives, zinc, &[], ports)
}

/// [`build`], with uutils/coreutils carried too.
///
/// A separate entry point rather than a fifth argument to [`build`]: most
/// callers carry no program at all, and would all have to say `None` twice.
pub(crate) fn build_with_utilities(
    program: Option<&Path>,
    natives: &[native::Built],
    zinc: Option<&[u8]>,
    uutils: &[(&str, Vec<u8>)],
    ports: &[ports::File],
) -> Result<Vec<u8>> {
    let program = program
        .map(|path| {
            std::fs::read(path)
                .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))
        })
        .transpose()?;
    build_with_shell(program.as_deref(), natives, zinc, uutils, ports)
}

/// K14's digest of an image (`docs/microkernel/K14.md` §2, K14.12): SHA-256 of its length in
/// whole pages as 8 little-endian bytes, then its pages, the last zero-padded, as a sealed
/// object's `Vmo::seal` hashes. An empty image is one page of zeros.
fn certified_digest(image: &[u8]) -> [u8; 32] {
    let pages = image.len().next_multiple_of(4096).max(4096);
    let mut framed = Vec::with_capacity(pages + 8);
    framed.extend_from_slice(&(pages as u64).to_le_bytes());
    framed.extend_from_slice(image);
    framed.resize(pages + 8, 0);
    crate::sha256::digest(&framed)
}

/// `etc/ferrix/certified` (`docs/microkernel/K14.md` §5) from `natives`: magic, version, count,
/// then digest and name. Each name is cut to 32 bytes, zero-padded.
fn certified_bytes(natives: &[native::Built]) -> Result<Vec<u8>> {
    const MOST: usize = 256;
    if natives.len() > MOST {
        return Err(Error::new(format!(
            "{} images will not fit K14's list of {MOST}",
            natives.len()
        )));
    }
    let mut out = Vec::with_capacity(12 + natives.len() * 64);
    out.extend_from_slice(b"FXCL");
    out.extend_from_slice(&1_u32.to_le_bytes());
    out.extend_from_slice(&(natives.len() as u32).to_le_bytes());
    for image in natives {
        out.extend_from_slice(&certified_digest(&image.bytes));
        let mut name = [0_u8; 32];
        for (to, from) in name.iter_mut().zip(image.name.as_bytes()) {
            *to = *from;
        }
        out.extend_from_slice(&name);
    }
    Ok(out)
}

/// Whether a card's copy may remake its digests: not at a claim, whose list is its evidence's.
fn may_remake_digests(level: &str) -> bool {
    level == "none"
}

/// The files that name a program by its bytes: K14's list and a partition's description.
const DIGEST_FILES: [&str; 2] = ["etc/ferrix/certified", "etc/ferrix/partitions"];

/// Whether `archive` carries any of [`DIGEST_FILES`].
fn carries_digests(archive: &[u8]) -> bool {
    DIGEST_FILES
        .iter()
        .any(|name| entry_of(archive, name).is_some())
}

/// `archive` with the digests it carries made again from the programs it holds, for an archive
/// whose programs were changed after it was built, stripped for a card: K14's list and a
/// partition's description name a program by its bytes, and an image that no longer
/// matches them is refused at its start. An archive that carries neither is returned as it is,
/// at any level: there is nothing to remake, so nothing of a claim's is rewritten.
pub(crate) fn digests_of_what_it_holds(archive: &[u8]) -> Result<Vec<u8>> {
    if !carries_digests(archive) {
        return Ok(archive.to_vec());
    }
    let level = crate::flags::this_run()?.level.clone();
    if !may_remake_digests(&level) {
        return Err(Error::new(format!(
            "an image at level {level} would have its list and description remade from what it \
             holds: a claim's come from its evidence (ledger 7275 L3.4)"
        )));
    }
    let mut programs: Vec<(String, Vec<u8>)> = Vec::new();
    let _ = with_files_changed(archive, |name, data| {
        if data.starts_with(b"\x7fELF") {
            let last = name.rsplit('/').next().unwrap_or(name);
            programs.push((last.to_owned(), data.to_vec()));
        }
        Ok(None)
    })?;
    let holds = |wanted: &[u8]| {
        programs
            .iter()
            .find(|(name, _)| name.as_bytes() == wanted)
            .map(|(_, bytes)| bytes.as_slice())
    };
    with_files_changed(archive, |name, data| match name {
        "etc/ferrix/certified" => {
            let mut list = data.to_vec();
            for entry in list
                .get_mut(12..)
                .unwrap_or_default()
                .as_chunks_mut::<64>()
                .0
            {
                let (digest, named) = entry.split_at_mut(32);
                let end = named.iter().position(|byte| *byte == 0).unwrap_or(32);
                if let Some(bytes) = named.get(..end).and_then(holds) {
                    digest.copy_from_slice(&certified_digest(bytes));
                }
            }
            Ok(Some(list))
        }
        // The description stays as it was built: a card's stripper leaves every file it names
        // as it was ([`changed_but_named`]), so each digest in it still holds. Remaking it from
        // the file server alone dropped every native service's rows (a box image's apps).
        _ => Ok(None),
    })
}

/// The files `archive`'s description (`etc/ferrix/partitions`) names: every partition's and
/// unit's image and every handed file. Empty when it carries none or it does not read.
pub(crate) fn named_by_description(archive: &[u8]) -> std::collections::BTreeSet<String> {
    named_where(archive, |_| true)
}

/// [`named_by_description`], of the rows `wanted` takes.
fn named_where(
    archive: &[u8],
    wanted: impl Fn(&ferrix_partition_desc::Partition<'_>) -> bool,
) -> std::collections::BTreeSet<String> {
    let mut named = std::collections::BTreeSet::new();
    let Some(bytes) = entry_of(archive, "etc/ferrix/partitions") else {
        return named;
    };
    let Ok(description) = ferrix_partition_desc::Description::parse(bytes) else {
        return named;
    };
    let text = |bytes: &[u8]| {
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        String::from_utf8_lossy(bytes.get(..end).unwrap_or_default()).into_owned()
    };
    for partition in description.partitions().filter(wanted) {
        let _new = named.insert(text(partition.image()));
        for (path, _, _) in partition.handed() {
            let _new = named.insert(text(path));
        }
    }
    named
}

/// [`with_files_changed`], leaving every file the description names as it is: a stripper's
/// change of one of them would no longer match its digest there. The machine's own partition
/// alone has none to match.
pub(crate) fn changed_but_named(
    archive: &[u8],
    mut change: impl FnMut(&str, &[u8]) -> Result<Option<Vec<u8>>>,
) -> Result<Vec<u8>> {
    let named = named_where(archive, |row| {
        row.role() != ferrix_partition_desc::ROLE_MACHINE
    });
    with_files_changed(archive, |name, data| {
        if named.contains(name) {
            Ok(None)
        } else {
            change(name, data)
        }
    })
}

/// Whether an image whose files are `ports` carries `netd`: a test asked for it
/// (`FERRIX_TEST_NETD`), or its description gives a native service a `net` link (NS-6a), which
/// only `netd` can serve. Read from the description's bytes, as the kernel and the manager read
/// them, never from an app's name.
fn netd_wanted(ports: &[ports::File]) -> bool {
    std::env::var_os("FERRIX_TEST_NETD").is_some() || holds_a_net_link(ports)
}

/// Whether `ports`' description (`etc/ferrix/partitions`) holds a link of kind `net`.
fn holds_a_net_link(ports: &[ports::File]) -> bool {
    ports
        .iter()
        .filter(|file| file.path == "etc/ferrix/partitions")
        .any(|file| match &file.content {
            ports::Content::Bytes(bytes) => ferrix_partition_desc::Description::parse(bytes)
                .is_ok_and(|description| {
                    description
                        .links()
                        .any(|link| link.kind() == ferrix_partition_desc::LINK_NET)
                }),
            _ => false,
        })
}

/// `natives` without `netd` when it is not `wanted`: `None` when nothing is left out.
fn natives_for(natives: &[native::Built], wanted: bool) -> Option<Vec<native::Built>> {
    if wanted
        || !natives
            .iter()
            .any(|built| built.name == native::NETD.binary)
    {
        return None;
    }
    Some(
        natives
            .iter()
            .filter(|built| built.name != native::NETD.binary)
            .cloned()
            .collect(),
    )
}

/// The list a `fast` or `max` image carries, and no other (ledger 7011 LV.3). **Development
/// only**: it names every native image this build made, so that a driver of a held node can pass
/// on these images. No review of any image stands behind it, and it implies no certification:
/// a certified item's list comes from that item's evidence, M7's.
fn certified_list(natives: &[native::Built]) -> Result<Option<ports::File>> {
    if !matches!(crate::flags::asked_profile().as_str(), "fast" | "max") {
        return Ok(None);
    }
    // At a claim this list would be false: M7's comes from that item's evidence (ledger 7184 Q.2).
    let level = crate::flags::this_run()?.level.clone();
    if level != "none" {
        return Err(Error::new(format!(
            "a {} image at level {level} would carry the development-only certified list, which \
             names every native image: a certified item's list comes from its evidence",
            crate::flags::asked_profile()
        )));
    }
    println!(
        "  certified list: {} native images, development-only, no certification implied",
        natives.len()
    );
    Ok(Some(ports::File {
        path: "etc/ferrix/certified".to_owned(),
        mode: 0o644,
        content: ports::Content::Bytes(certified_bytes(natives)?),
    }))
}

/// Whether busybox gets the name `applet` in `/bin`. A name there can only be
/// one program: zinc owns `sh` when it is carried, uutils owns every name it
/// implements, and a carried program owns its own -- the desktop's `reboot`,
/// which can say where the machine comes back up. busybox gets the rest,
/// which is still most of the list.
fn busybox_owns(
    applet: &str,
    zinc: bool,
    uutils: &[(&str, Vec<u8>)],
    ports: &[ports::File],
) -> bool {
    let path = format!("bin/{applet}");
    !(zinc && ZINC_NAMES.contains(&applet)
        || owned_by_family(uutils, applet)
        || ports.iter().any(|file| file.path == path))
}

/// Busybox at [`PROGRAM_PATH`] and a link for each applet nothing else has the name of, for an
/// image whose pid 1 it is not: `carried` and `uutils` are what the image has already.
pub(crate) fn tools(
    busybox: &[u8],
    uutils: &[(&str, Vec<u8>)],
    carried: &[ports::File],
) -> Vec<ports::File> {
    let program = ports::File {
        path: PROGRAM_PATH.to_owned(),
        mode: 0o755,
        content: ports::Content::Bytes(busybox.to_vec()),
    };
    let links = APPLETS
        .iter()
        .filter(|applet| busybox_owns(applet, true, uutils, carried))
        .map(|applet| ports::File {
            path: format!("bin/{applet}"),
            mode: 0o777,
            content: ports::Content::Link("busybox".to_owned()),
        });
    core::iter::once(program).chain(links).collect()
}

/// The bytes of the regular file `name` in the newc archive `archive`, by
/// its headers alone: what the image carries, read back from the archive the
/// image was given.
pub(crate) fn entry_of<'a>(archive: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let field = |header: &[u8], index: usize| -> Option<usize> {
        let text = core::str::from_utf8(header.get(6 + 8 * index..14 + 8 * index)?).ok()?;
        usize::from_str_radix(text, 16).ok()
    };
    let pad = |at: usize| at.div_ceil(4) * 4;
    let mut at = 0;
    while let Some(header) = archive.get(at..at + 110) {
        if header.get(..6) != Some(MAGIC) {
            return None;
        }
        let (size, name_size) = (field(header, 6)?, field(header, 11)?);
        let entry = archive.get(at + 110..at + 110 + name_size.checked_sub(1)?)?;
        let data = pad(at + 110 + name_size);
        if entry == b"TRAILER!!!" {
            return None;
        }
        if entry == name.as_bytes() {
            return archive.get(data..data + size);
        }
        at = pad(data + size);
    }
    None
}

/// One entry of a newc archive as [`entries`] reads it back.
pub(crate) struct Entry<'a> {
    pub(crate) name: &'a str,
    /// Whether it is a symbolic link, whose data is then its target.
    pub(crate) link: bool,
    pub(crate) data: &'a [u8],
}

/// Every entry of the newc archive `archive`, by its headers alone, up to
/// the trailer; `None` for an archive that does not read as newc.
pub(crate) fn entries(archive: &[u8]) -> Option<Vec<Entry<'_>>> {
    let field = |header: &[u8], index: usize| -> Option<usize> {
        let text = core::str::from_utf8(header.get(6 + 8 * index..14 + 8 * index)?).ok()?;
        usize::from_str_radix(text, 16).ok()
    };
    let pad = |at: usize| at.div_ceil(4) * 4;
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(header) = archive.get(at..at + 110) {
        if header.get(..6) != Some(MAGIC) {
            return None;
        }
        let (mode, size, name_size) = (field(header, 1)?, field(header, 6)?, field(header, 11)?);
        let name = archive.get(at + 110..at + 110 + name_size.checked_sub(1)?)?;
        let name = core::str::from_utf8(name).ok()?;
        let data = pad(at + 110 + name_size);
        if name == "TRAILER!!!" {
            return Some(out);
        }
        out.push(Entry {
            name,
            link: u32::try_from(mode).ok()? & 0o170_000 == S_IFLNK,
            data: archive.get(data..data + size)?,
        });
        at = pad(data + size);
    }
    None
}

/// Keep the image manifest `initramfs` carries as `build/<arch>/image-manifest`,
/// for `check-boot-line.py` to compare with the profile (docs/BUILD-FLAGS.md
/// §5.1; ledger 3623 (R19)). An archive without one leaves no file, which
/// the comparison refuses.
///
/// # Errors
///
/// When the file cannot be written or removed.
pub(crate) fn keep_image_manifest(arch: crate::paths::Arch, initramfs: &[u8]) -> Result<()> {
    let kept = crate::paths::build_dir(arch).join("image-manifest");
    match entry_of(initramfs, crate::flags::IMAGE_MANIFEST) {
        Some(bytes) => std::fs::write(&kept, bytes)?,
        None if kept.exists() => std::fs::remove_file(&kept)?,
        None => {}
    }
    Ok(())
}

/// What the image says of itself, into `archive`: its host name, and its
/// manifest for ring 3 (docs/BUILD-FLAGS.md §5.1), after refusing the
/// settings writer in an image whose profile does not carry it (§3.1).
///
/// # Errors
///
/// As [`crate::flags::this_image`], [`refuse_settings_writer`] and the
/// archive.
fn add_identity(
    archive: &mut Newc,
    natives: &[native::Built],
    ports: &[ports::File],
) -> Result<()> {
    archive.file("etc/hostname", 0o644, b"ferrix\n")?;
    let (manifest, writer) = crate::flags::this_image()?;
    refuse_settings_writer(natives, ports, &writer)?;
    refuse_package_manager(ports, &crate::flags::image_value("packages")?)?;
    archive.file(crate::flags::IMAGE_MANIFEST, 0o644, manifest.as_bytes())
}

/// The programs and files of the settings writer (docs/SETTINGS-WRITER.md;
/// docs/BUILD-FLAGS.md §3.1, `settings_writer`): settingsd and settingsctl
/// by name wherever they are installed, and the `settings.*` authd policies.
const SETTINGS_WRITER_PROGRAMS: [&str; 2] = ["settingsd", "settingsctl"];
/// What lode says after a reload, and only then.
const LODE_RELOADS: &[u8] = b"reloaded: ";
/// Whether `haystack` holds `needle`.
fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
/// Where authd's policies are, of which the writer's are `settings.*`.
const SETTINGS_POLICIES: &str = "etc/ferrix/auth/services/settings.";

/// Refuse an image whose profile has `settings_writer = "absent"` and that
/// carries any part of the writer (ledger 3558 (13), 3623 (R18)), as
/// `drvupdated` is refused outside its test.
///
/// # Errors
///
/// When `writer` is `absent` and a native program or an installed file is
/// one of them.
fn refuse_settings_writer(
    natives: &[native::Built],
    ports: &[ports::File],
    writer: &str,
) -> Result<()> {
    if writer != "absent" {
        return Ok(());
    }
    let carried = natives
        .iter()
        .map(|built| built.name)
        .chain(ports.iter().map(|file| file.path.as_str()))
        .find(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            SETTINGS_WRITER_PROGRAMS.contains(&name) || path.starts_with(SETTINGS_POLICIES)
        });
    // The part no name shows: lode's own reload (ledger 3623 (R18)), by what only it says.
    let carried = carried.or_else(|| {
        natives
            .iter()
            .find(|built| built.name == "lode" && holds(&built.bytes, LODE_RELOADS))
            .map(|_| "lode's reload")
    });
    match carried {
        Some(path) => Err(Error::new(format!(
            "this image's profile has settings_writer = \"absent\", and it carries {path}, which is \
             the settings writer's (docs/BUILD-FLAGS.md 3.1; the consultant's ledger 3558 (13))"
        ))),
        None => Ok(()),
    }
}

/// Refuse an image whose profile has `packages = "absent"` and that carries
/// the package manager (ledger 12854 P1, 12855 H4), as the settings writer
/// is refused.
///
/// # Errors
///
/// When `packages` is `absent` and an installed file is `/bin/pkg`.
fn refuse_package_manager(ports: &[ports::File], packages: &str) -> Result<()> {
    if packages != "absent" {
        return Ok(());
    }
    match ports.iter().find(|file| file.path == crate::pkg::PROGRAM) {
        Some(file) => Err(Error::new(format!(
            "this image's profile has packages = \"absent\", and it carries /{}, the package \
             manager (docs/BUILD-FLAGS.md 3.1; the consultant's ledger 12854 P1)",
            file.path
        ))),
        None => Ok(()),
    }
}

/// [`build`], with the program's bytes rather than its path and no zinc.
#[cfg(test)]
fn build_with(program: Option<&[u8]>, natives: &[native::Built]) -> Result<Vec<u8>> {
    build_with_shell(program, natives, None, &[], &[])
}

/// [`build`], with the program's bytes rather than its path.
#[expect(
    clippy::too_many_lines,
    reason = "one archive, each kind of content in its place in the order the kernel reads them"
)]
fn build_with_shell(
    program: Option<&[u8]>,
    natives: &[native::Built],
    zinc: Option<&[u8]>,
    uutils: &[(&str, Vec<u8>)],
    ports: &[ports::File],
) -> Result<Vec<u8>> {
    crate::kernel_shape::refuse_executable_copies(natives)?;
    // Before any digest is taken: a description names `btrfsd` by the digest of its bytes,
    // so what is stripped after it leaves that one program whole.
    let without_symbols: Vec<native::Built>;
    let natives = if crate::fat::strips_kernel() {
        without_symbols = crate::flash::stripped_natives(natives)?;
        without_symbols.as_slice()
    } else {
        natives
    };
    // An image build's apps' service rows (NS-5a): the description written from them and
    // judged against the policy, in the mark's place; the mark itself is never archived.
    let services_marked: Vec<ports::File>;
    let ports = match crate::services::take_mark(ports)? {
        Some((rows, from_test, kept)) => {
            if kept.iter().any(|file| file.path == "etc/ferrix/partitions") {
                return Err(Error::new(
                    "an image with service rows and a description of its own: one source of rows",
                ));
            }
            let description = crate::services::described(&rows, from_test, &kept, natives)?;
            services_marked = kept.into_iter().chain([description]).collect();
            services_marked.as_slice()
        }
        None => ports,
    };
    // netd only where the description gives a native service a `net` link, or a test asked
    // for it: built for every `personality=user` image, carried by none that has no use for it.
    let netd_kept: Vec<native::Built>;
    let natives = match natives_for(natives, netd_wanted(ports)) {
        Some(kept) => {
            netd_kept = kept;
            netd_kept.as_slice()
        }
        None => natives,
    };
    let served = crate::kernel_shape::server_description(natives)?.filter(|_| {
        !ports
            .iter()
            .any(|file| file.path == "etc/ferrix/partitions")
    });
    let listed = certified_list(natives)?;
    let with_server: Vec<ports::File>;
    let ports = if served.is_some() || listed.is_some() {
        with_server = ports.iter().cloned().chain(served).chain(listed).collect();
        with_server.as_slice()
    } else {
        ports
    };
    // A sabotaged authd goes into test-auth's control images and no other.
    crate::auth::refuse_sabotaged(ports)?;
    // drvupdated goes into test-restart --update's images and no other, and
    // testseconds into test-driver-model's.
    native::refuse_updater(natives)?;
    // tpm-r2-unseal into test-tpm-r2's images and no other (ledger 12038 A3).
    crate::tpm_rows::refuse_unseal_program(ports)?;
    refuse_too_many_drivers(natives)?;
    let mut archive = Newc::new();
    archive.directory(".", 0o755)?;
    for (name, permissions) in [
        ("bin", 0o755),
        ("dev", 0o755),
        ("etc", 0o755),
        ("etc/ferrix", 0o755),
        ("proc", 0o555),
        ("tmp", 0o1777),
    ] {
        archive.directory(name, permissions)?;
    }
    add_identity(&mut archive, natives, ports)?;
    let link = format!("{MARKER_PATH}.link");
    archive.hard_linked(&[MARKER_PATH, &link], 0o644, MARKER)?;
    archive.symlink(&format!("{MARKER_PATH}.symlink"), "initramfs")?;
    // Only when there are any, so an archive without them is the bytes it was
    // before native programs existed.
    if !natives.is_empty() {
        archive.directory(native::DIRECTORY, 0o755)?;
        archive.directory("lib", 0o755)?;
        archive.directory(native::DRIVERS, 0o755)?;
        let mut manifest = String::new();
        for built in natives {
            let path = format!("{}/{}", built.directory, built.name);
            archive.file(&path, 0o755, &built.bytes)?;
            if built.directory == native::DRIVERS {
                manifest.push_str(built.name);
                manifest.push('\n');
            }
        }
        // What the kernel reads to know the drivers, one name per line.
        let path = format!("{}/{}", native::DRIVERS, native::MANIFEST);
        archive.file(&path, 0o644, manifest.as_bytes())?;
    }
    if let Some(program) = program {
        // Who uid 0 is, for the applets that ask by name -- `whoami`, `id`,
        // `ls -l` -- and a user who is not root, whom `test-vfs` becomes with
        // `su` to be refused what only root may do. Only beside a program, so
        // the archive without one stays the bytes the kernel's boot check
        // reads.
        archive.file(
            "etc/passwd",
            0o644,
            b"root:x:0:0:root:/:/bin/sh\nferrix:x:1000:1000:ferrix:/home/ferrix:/bin/zsh\n",
        )?;
        archive.file("etc/group", 0o644, b"root:x:0:\nferrix:x:1000:\n")?;
        // Where the C library's resolver asks. `10.0.2.3` is the gateway's
        // forwarder, which is where slirp puts one too, so a guest configured
        // by DHCP and a guest configured by hand agree.
        archive.file("etc/resolv.conf", 0o644, b"nameserver 10.0.2.3\n")?;
        // What is mounted, for the programs that read it. Ferrix mounts `/`
        // and `/data` itself, from the command line (the Linux personality's `fs/root_disk.rs`,
        // `data_disk.rs`), and nothing here mounts from this file. But every
        // Linux has one, and btop reads its list of disks from it by default:
        // with none, its memory panel's collection failed every time on the
        // file's missing timestamp, and the disks box stayed empty.
        archive.file("etc/fstab", 0o644, FSTAB)?;
        // What the interactive shell runs first, through `ENV`: `eth0` by
        // DHCP, when there is one and nothing has configured it, with the
        // script `udhcpc` runs as the lease comes. `test-net` runs `udhcpc`
        // itself and never starts an interactive shell.
        archive.file("etc/profile", 0o644, profile(ports)?.as_bytes())?;
        for directory in ["usr", "usr/share", "usr/share/udhcpc"] {
            archive.directory(directory, 0o755)?;
        }
        archive.file(UDHCPC_SCRIPT_PATH, 0o755, UDHCPC_SCRIPT)?;
        // A home the user owns: `su - ferrix` starts there, and a home root
        // owned would be a home its user cannot write in.
        archive.directory("home", 0o755)?;
        archive.directory_owned("home/ferrix", 0o755, USER)?;
        archive.file(PROGRAM_PATH, 0o755, program)?;
        for applet in APPLETS {
            if busybox_owns(applet, zinc.is_some(), uutils, ports) {
                archive.symlink(&format!("bin/{applet}"), "busybox")?;
            }
        }
    }
    // uutils/coreutils, whether or not a program is beside it, for zinc's
    // reason below: an image whose pid 1 is `/sbin/init` carries no program,
    // and its getty's shell found no `sleep` while the archive had been
    // handed every utility (`docs/INIT.md`, L10). The boot check carries none
    // and its archive stays the bytes it was.
    for (name, bytes) in uutils {
        archive.file(&format!("{UUTILS_DIR}/{name}"), 0o755, bytes)?;
        // Relative, as busybox's are: the links are in the directory the
        // program is in.
        for link in links_of(name) {
            archive.symlink(&format!("{UUTILS_DIR}/{link}"), name)?;
        }
    }
    // zinc, whether or not busybox is beside it: `run-compositor` boots the
    // compositor as init, with no program carried at all, and starts zinc on
    // a pseudoterminal directly (`docs/DISPLAY.md`'s desktop). It was written
    // only inside the branch above, which needs a program, so that boot
    // forked a shell that was never actually in the archive -- the same
    // mistake the ports below were already moved out of. Outside the branch,
    // because a caller that hands over zinc's bytes means it to be there
    // whether or not busybox is too; the boot check carries neither and its
    // archive stays the bytes it was.
    if let Some(zinc) = zinc {
        archive.file(ZINC_PATH, 0o755, zinc)?;
        for name in ZINC_NAMES {
            archive.symlink(&format!("bin/{name}"), "zinc")?;
        }
    }
    // oh-my-zsh, wherever zinc is: the configuration the shell starts with,
    // carried by the image rather than installed into a guest by hand, since
    // a guest may have no network to install it over and would lose it at the
    // next boot in any case. `/etc/zshrc`, which sources it, comes with it.
    let configuration = omz::beside(zinc)?;
    // The files a caller asked to carry: the ports, and whatever else a test
    // needs beside init -- `cargo xtask test-compositor` carries the
    // compositor's clients this way. Outside the branch above, because a file
    // named here is one the caller means to be there whether or not a shell
    // is; the boot check's archive is unchanged either way, since it names
    // none. `bin` and `etc` are made above; any other directory a file is in
    // is made the first time one needs it.
    let mut made = vec!["bin".to_owned(), "etc".to_owned()];
    // The native programs' directories are made above too, and a library
    // `test-shell` carries goes in `lib` beside the drivers.
    if !natives.is_empty() {
        made.extend([native::DIRECTORY, "lib", native::DRIVERS].map(str::to_owned));
    }
    for file in ports.iter().chain(&configuration) {
        let mut directory = String::new();
        let parents = file.path.split('/').collect::<Vec<_>>();
        for name in parents.iter().take(parents.len().saturating_sub(1)) {
            if !directory.is_empty() {
                directory.push('/');
            }
            directory.push_str(name);
            if !made.contains(&directory) {
                archive.directory(&directory, 0o755)?;
                made.push(directory.clone());
            }
        }
        match &file.content {
            ports::Content::Bytes(bytes) => archive.file(&file.path, file.mode, bytes)?,
            ports::Content::Link(target) => archive.symlink(&file.path, target)?,
            ports::Content::Directory => {
                if !made.contains(&file.path) {
                    archive.directory(&file.path, file.mode)?;
                    made.push(file.path.clone());
                }
            }
        }
    }
    archive.finish()
}

/// Refuse `natives` when they hold more drivers than one DEVICES message
/// names (`ferrix_devmgr_proto::MAX_DRIVERS`): the kernel could not hand
/// them to devmgr, and the boot would stop at stage 10 with FX-1006, "more
/// drivers than one DEVICES message names". It counts the built programs in
/// `lib/drivers`, where the kernel counts `MANIFEST`'s lines: the two agree
/// because `build_with_shell` writes the manifest from this same list.
fn refuse_too_many_drivers(natives: &[native::Built]) -> Result<()> {
    let drivers = natives
        .iter()
        .filter(|built| built.directory == native::DRIVERS)
        .count();
    if drivers > ferrix_devmgr_proto::MAX_DRIVERS {
        return Err(Error::new(format!(
            "this image carries {drivers} drivers in {}, more than the {} one DEVICES message \
             names (ferrix_devmgr_proto::MAX_DRIVERS): the kernel would stop at stage 10 with \
             FX-1006",
            native::DRIVERS,
            ferrix_devmgr_proto::MAX_DRIVERS
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A description made by the generator from `rows`, over an image root holding `images`.
    fn description(tag: &str, rows: &str, images: &[&str]) -> Vec<u8> {
        let root = std::env::temp_dir().join(format!("xtask-desc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for image in images {
            let at = root.join(image);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, b"\x7fELF image").unwrap();
        }
        let file = crate::first_processes::described(&root, rows).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        match file.content {
            ports::Content::Bytes(bytes) => bytes,
            _ => panic!("a description is bytes"),
        }
    }

    const NET_ROWS: &str = "[[partition]]\nname = \"echo\"\nimage = \"sbin/service-echo\"\nrole = \"service\"\n\
app = \"echo\"\nreserve_pages = 1024\nlimit_bytes = 33554432\nrestarts = 1\n\n\
[[link]]\nfrom = \"echo\"\nkind = \"net\"\nname = \"net\"\ntcp = [7]\n\
ranges = [{ protocol = \"tcp\", first = 61000, last = 61099 }]\n";

    const QUIET_ROWS: &str = "[[partition]]\nname = \"probe\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\n\
app = \"probe\"\nreserve_pages = 256\nlimit_bytes = 16777216\nrestarts = 0\n";

    fn archive_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Newc::new();
        for (name, bytes) in files {
            out.entry(name, S_IFREG | 0o644, 1, 1, (0, 0), bytes)
                .unwrap();
        }
        out.finish().unwrap()
    }

    /// A card's stripper changes the programs no description names, and leaves the
    /// description and every file it names as built, so its digests still hold.
    #[test]
    fn a_stripped_archive_keeps_its_description_and_what_it_names() {
        // linuxd among them, whose row has no digest to hold.
        let rows = format!("{}{NET_ROWS}", crate::services::MACHINE_ROW);
        let described = description("strip", &rows, &["sbin/service-echo", "sbin/linuxd"]);
        let archive = archive_of(&[
            ("etc/ferrix/partitions", &described),
            ("sbin/service-echo", b"\x7fELF image"),
            ("sbin/linuxd", b"\x7fELF image"),
            ("bin/other", b"\x7fELF other with symbols"),
        ]);
        let named = named_by_description(&archive);
        assert!(named.contains("sbin/service-echo") && named.contains("sbin/linuxd"));
        let stripped = changed_but_named(&archive, |_, data| {
            Ok(data
                .starts_with(b"\x7fELF")
                .then(|| b"\x7fELF stripped".to_vec()))
        })
        .unwrap();
        assert_eq!(
            entry_of(&stripped, "etc/ferrix/partitions"),
            Some(&described[..])
        );
        assert_eq!(
            entry_of(&stripped, "sbin/service-echo"),
            Some(&b"\x7fELF image"[..])
        );
        for name in ["bin/other", "sbin/linuxd"] {
            assert_eq!(entry_of(&stripped, name), Some(&b"\x7fELF stripped"[..]));
        }
    }

    /// A root on the disk leaves in the initramfs what the description names, wherever an app
    /// installed it: the kernel starts services from the archive, and panics at one it lacks.
    #[test]
    fn a_boot_archive_keeps_every_file_the_description_names() {
        let rows = NET_ROWS.replace("sbin/service-echo", "usr/lib/echo/unit");
        let described = description("boot", &rows, &["usr/lib/echo/unit"]);
        let system = archive_of(&[
            ("etc/ferrix/partitions", &described),
            ("usr", b""),
            ("usr/lib", b""),
            ("usr/lib/echo", b""),
            ("usr/lib/echo/unit", b"\x7fELF image"),
            ("usr/lib/echo/unit.txt", b"about it"),
            ("usr/lib/echoes", b"another's"),
        ]);
        let small = crate::disk_root::boot_archive(&system).unwrap();
        let names: Vec<&str> = entries(&small)
            .unwrap()
            .iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(
            names,
            [
                "etc/ferrix/partitions",
                "usr",
                "usr/lib",
                "usr/lib/echo",
                "usr/lib/echo/unit"
            ]
        );
    }

    /// `netd` goes where the description gives a native service a `net` link, and nowhere
    /// else (without a test's `FERRIX_TEST_NETD`).
    #[test]
    fn netd_is_carried_where_a_net_link_is_described() {
        let file = |bytes: Vec<u8>| ports::File {
            path: "etc/ferrix/partitions".to_owned(),
            mode: 0o644,
            content: ports::Content::Bytes(bytes),
        };
        let net = [file(description("net", NET_ROWS, &["sbin/service-echo"]))];
        let quiet = [file(description(
            "quiet",
            QUIET_ROWS,
            &["sbin/service-probe"],
        ))];
        assert!(holds_a_net_link(&net));
        assert!(!holds_a_net_link(&quiet));
        assert!(!holds_a_net_link(&[]));
        assert_eq!(profile(&quiet).unwrap(), PROFILE);
        assert!(profile(&net).is_err());
        let [description] = &net;
        let client = ports::File {
            path: crate::dhcp::PROGRAM.to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(Vec::new()),
        };
        let held = profile(&[description.clone(), client]).unwrap();
        assert!(held.contains(LEASE_HELD));
        // The other client, busybox's, is only for an image without this one.
        let ours = held.replace("udhcpc -i eth0 -n -q", "");
        crate::dhcp::hold_the_lease(description, &ours).unwrap();
        let _ = crate::dhcp::hold_the_lease(description, PROFILE).expect_err("the client quits");
        let built = |name: &'static str| native::Built {
            name,
            directory: native::DRIVERS,
            bytes: b"\x7fELF".to_vec(),
        };
        let natives = [built("devmgr"), built(native::NETD.binary)];
        assert_eq!(natives_for(&natives, true), None);
        let left = natives_for(&natives, false).unwrap();
        assert_eq!(left, [built("devmgr")]);
        assert_eq!(natives_for(&left, false), None, "nothing to leave out");
    }

    #[test]
    fn a_claim_keeps_its_digests() {
        assert!(may_remake_digests("none"));
        assert!(!may_remake_digests("sc2"));
        assert!(!may_remake_digests("present"));
    }

    /// A `present` image carries no list and no description, so a stripped one has nothing to
    /// remake and is not refused; one that carries either is held to its level.
    #[test]
    fn only_a_carried_list_is_remade() {
        let archive = |name: &str| {
            let mut out = Newc::new();
            out.entry(name, S_IFREG | 0o644, 1, 1, (0, 0), b"bytes")
                .unwrap();
            out.finish().unwrap()
        };
        let plain = archive("bin/devmgr");
        assert!(!carries_digests(&plain));
        assert_eq!(digests_of_what_it_holds(&plain).unwrap(), plain);
        assert!(carries_digests(&archive("etc/ferrix/certified")));
        assert!(carries_digests(&archive("etc/ferrix/partitions")));
    }

    /// K14.12: this framing is the kernel's. The kernel's own boot check names this digest of
    /// one zero page, so a change on either side fails here.
    #[test]
    fn the_lists_framing_is_the_kernels() {
        let kernel = include_str!("../../../../src/kernel/core/object/sealing_check.rs");
        let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let zero = hex(certified_digest(&[0; 4096]));
        assert!(kernel.contains(&format!("\"{zero}\"")), "{zero}");
        assert_eq!(hex(certified_digest(&[])), zero);
        assert_eq!(hex(certified_digest(&[0; 17])), zero);
        assert_ne!(hex(certified_digest(&[1])), zero);
    }

    /// The form `ferrix_partition_desc::certified::parse` reads: header and entries, exactly.
    #[test]
    fn the_list_has_its_header_and_one_entry_per_image() {
        let natives = [native::Built {
            name: "a-name-longer-than-the-thirty-two-bytes-it-has",
            directory: "x",
            bytes: vec![1, 2, 3],
        }];
        let list = certified_bytes(&natives).unwrap();
        assert_eq!(&list[..4], b"FXCL");
        assert_eq!(list[4..8], 1_u32.to_le_bytes());
        assert_eq!(list[8..12], 1_u32.to_le_bytes());
        assert_eq!(list.len(), 12 + 64);
        assert_eq!(list[12..44], certified_digest(&[1, 2, 3]));
        assert_eq!(&list[44..76], &natives[0].name.as_bytes()[..32]);
    }

    /// [`entries`] reads back every name, which are links, and their data,
    /// up to the trailer, from an archive [`Newc`] wrote; bytes that are not
    /// newc read as nothing.
    #[test]
    fn entries_read_back_what_was_written() {
        let mut written = Newc::new();
        written.directory("bin", 0o755).unwrap();
        written.file("bin/a", 0o755, b"abc").unwrap();
        written.symlink("bin/b", "/data/b").unwrap();
        written.entry("TRAILER!!!", 0, 0, 1, ROOT, &[]).unwrap();
        let read = entries(&written.bytes).expect("a newc archive");
        let seen: Vec<(&str, bool, &[u8])> =
            read.iter().map(|e| (e.name, e.link, e.data)).collect();
        assert_eq!(
            seen,
            [
                ("bin", false, &b""[..]),
                ("bin/a", false, &b"abc"[..]),
                ("bin/b", true, &b"/data/b"[..]),
            ]
        );
        assert!(entries(&[b'x'; 200]).is_none());
    }

    /// A directory's time follows the names in it: another name moves it, a
    /// file's new contents do not, and files keep the fixed time.
    #[test]
    fn a_directory_time_moves_with_the_names_in_it_and_only_with_them() {
        let archive = |names: &[&str], data: &[u8]| {
            let mut written = Newc::new();
            written.directory("fonts", 0o755).unwrap();
            written.directory("fonts/inter", 0o755).unwrap();
            for name in names {
                written.file(name, 0o644, data).unwrap();
            }
            written.finish().unwrap()
        };
        let time = |bytes: &[u8], name: &str| {
            ferrix_cpio::Archive::new(bytes)
                .find(name)
                .unwrap()
                .unwrap()
                .mtime
        };
        let old = archive(&["fonts/dejavu.ttf"], b"a");
        let new = archive(&["fonts/dejavu.ttf", "fonts/plex.ttf"], b"a");
        let rewritten = archive(&["fonts/dejavu.ttf"], b"another font");

        assert_ne!(time(&old, "fonts"), time(&new, "fonts"));
        assert_eq!(time(&old, "fonts"), time(&rewritten, "fonts"));
        assert_eq!(time(&old, "fonts/inter"), time(&new, "fonts/inter"));
        assert_eq!(time(&new, "fonts/plex.ttf"), FIXED_MTIME);
        assert_eq!(
            archive(&["fonts/plex.ttf"], b"a"),
            archive(&["fonts/plex.ttf"], b"a")
        );
    }

    /// An image with more drivers than devmgr's protocol names is refused
    /// when it is built, and one with exactly that many is not.
    #[test]
    fn an_image_with_more_drivers_than_devices_names_is_refused() {
        let driver = |name| native::Built {
            name,
            directory: native::DRIVERS,
            bytes: b"\x7fELF".to_vec(),
        };
        let full = vec![driver("x"); ferrix_devmgr_proto::MAX_DRIVERS];
        assert!(build_with(None, &full).is_ok(), "MAX_DRIVERS drivers fit");
        let mut over = full;
        over.push(driver("y"));
        let refused = build_with(None, &over).expect_err("one more is refused");
        assert!(refused.to_string().contains("FX-1006"));
    }

    /// The settings writer goes only into an image whose profile has
    /// `settings_writer = "present"` (ledger 3558 (13), 3623 (R18)): with
    /// `absent`, settingsd, settingsctl and a `settings.*` authd policy are
    /// each refused, and an image without them is not.
    #[test]
    fn an_absent_packages_image_refuses_the_package_manager() {
        let pkg = ports::File {
            path: crate::pkg::PROGRAM.to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(b"pkg".to_vec()),
        };
        let other = ports::File {
            path: "bin/pkgx".to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(b"x".to_vec()),
        };
        let refused =
            refuse_package_manager(std::slice::from_ref(&pkg), "absent").expect_err("refused");
        assert!(
            refused.to_string().contains("packages = \"absent\""),
            "{refused}"
        );
        assert!(refuse_package_manager(std::slice::from_ref(&pkg), "development").is_ok());
        assert!(refuse_package_manager(std::slice::from_ref(&other), "absent").is_ok());
    }

    #[test]
    fn an_absent_settings_writer_image_refuses_the_writer() {
        let native = |name| native::Built {
            name,
            directory: "sbin",
            bytes: b"\x7fELF".to_vec(),
        };
        let policy = ports::File {
            path: "etc/ferrix/auth/services/settings.hostname".to_owned(),
            mode: 0o644,
            content: ports::Content::Bytes(b"Callers=root\n".to_vec()),
        };
        for natives in [[native("settingsd")], [native("settingsctl")]] {
            let refused = refuse_settings_writer(&natives, &[], "absent").expect_err("refused");
            assert!(refused.to_string().contains("the settings writer's"));
        }
        assert!(refuse_settings_writer(&[], std::slice::from_ref(&policy), "absent").is_err());
        assert!(refuse_settings_writer(&[native("settingsd")], &[policy], "present").is_ok());
        assert!(refuse_settings_writer(&[native("devmgr")], &[], "absent").is_ok());
        // Lode's reload, which no name shows (ledger 3623 (R18)).
        let lode = |bytes: &[u8]| native::Built {
            name: "lode",
            directory: "sbin",
            bytes: bytes.to_vec(),
        };
        let refused =
            refuse_settings_writer(&[lode(b"xreloaded: y")], &[], "absent").expect_err("refused");
        assert!(refused.to_string().contains("lode's reload"));
        assert!(refuse_settings_writer(&[lode(b"nothing")], &[], "absent").is_ok());
        assert!(refuse_settings_writer(&[lode(b"xreloaded: y")], &[], "present").is_ok());
    }

    /// An archive's manifest is read back from its own headers.
    #[test]
    fn the_image_manifest_is_read_back_from_the_archive() {
        let archive = build_with(None, &[]).expect("an archive");
        let manifest = entry_of(&archive, crate::flags::IMAGE_MANIFEST).expect("a manifest");
        assert!(manifest.starts_with(b"format=1\nprofile="));
        assert_eq!(entry_of(&archive, "etc/ferrix/no-such-file"), None);
    }

    /// `drvupdated` goes into `test-restart --update`'s images alone (the
    /// certification consultant's C1 and K3, 2026-10-07): an archive that
    /// carries it is refused in any run that did not allow it, as every
    /// test here does not.
    #[test]
    fn no_image_carries_the_driver_update_helper_unasked() {
        let helper = native::Built {
            name: native::UPDATER.binary,
            directory: native::DRIVERS,
            bytes: b"\x7fELF".to_vec(),
        };
        let refused = build_with(None, &[helper]).expect_err("the helper is refused");
        assert!(refused.to_string().contains("carries drvupdated"));
        assert!(
            build_with(None, &[]).is_ok(),
            "an archive without it is built"
        );
    }

    #[test]
    fn a_carried_program_keeps_its_name_from_busybox() {
        let reboot = [ports::File {
            path: "bin/reboot".to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(b"\x7fELF".to_vec()),
        }];
        assert!(
            !busybox_owns("reboot", false, &[], &reboot),
            "the carried reboot"
        );
        assert!(
            busybox_owns("reboot", false, &[], &[]),
            "busybox's otherwise"
        );
        assert!(busybox_owns("ls", false, &[], &reboot), "every other name");
        assert!(!busybox_owns("sh", true, &[], &[]), "zinc's sh");
    }

    #[test]
    fn a_file_asked_for_is_carried_without_a_shell_beside_it() {
        // `cargo xtask test-compositor` boots the compositor as init, with no
        // busybox at all, and its clients have to be in the archive. They were
        // not until this moved out of the branch that needs a program.
        let program: &[u8] = b"\x7fELF not really";
        let carried = [ports::File {
            path: "bin/pattern".to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(program.to_vec()),
        }];
        let bytes = build(None, &[], None, &carried).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        let found = archive.find("bin/pattern").unwrap().unwrap();
        assert_eq!(found.data, program);
        assert_eq!(found.mode & 0o777, 0o755, "it has to be runnable");
        // And an archive that was asked for none is the one it always was,
        // which is what keeps the boot check's bytes the same.
        assert_eq!(
            build(None, &[], None, &[]).unwrap(),
            build(None, &[], None, &[]).unwrap()
        );
        assert!(
            ferrix_cpio::Archive::new(&build(None, &[], None, &[]).unwrap())
                .find("bin/pattern")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_file_changed_after_the_archive_is_built_reads_back_changed_and_nothing_else_moves() {
        let program: &[u8] = b"\x7fELF with its symbols";
        let bytes = build_with(Some(program), &[]).unwrap();
        // Nothing changed is the same bytes, so the rewrite loses no field.
        assert_eq!(with_files_changed(&bytes, |_, _| Ok(None)).unwrap(), bytes);

        let changed = with_files_changed(&bytes, |name, data| {
            Ok((name == PROGRAM_PATH).then(|| data[..4].to_vec()))
        })
        .unwrap();
        let archive = ferrix_cpio::Archive::new(&changed);
        assert_eq!(
            archive.find(PROGRAM_PATH).unwrap().unwrap().data,
            b"\x7fELF"
        );
        // The hard link's data rides on its last name.
        let link = format!("{MARKER_PATH}.link");
        assert_eq!(archive.find(&link).unwrap().unwrap().data, MARKER);
        assert_eq!(
            archive.summary().unwrap().entries,
            ferrix_cpio::Archive::new(&bytes).summary().unwrap().entries
        );
    }

    #[test]
    fn what_follows_the_native_programs_begins_a_page_and_is_an_archive_of_the_rest() {
        let names = |archive: &[u8]| -> Vec<String> {
            let entries = entries(archive).expect("it reads back");
            entries.iter().map(|entry| entry.name.to_owned()).collect()
        };
        let files: [(&str, u32, &[u8]); 6] = [
            ("sbin/init", 0o755, b"init"),
            ("sbin/linuxd", 0o755, &[7; 5000]),
            ("lib/drivers/MANIFEST", 0o644, b"blk\n"),
            ("lib/drivers/blk", 0o755, b"driver"),
            ("sbin/devmgr", 0o755, b"devmgr"),
            ("etc/hostname", 0o644, b"ferrix"),
        ];
        let plain = plain(&["sbin", "lib", "lib/drivers", "etc"], &files).unwrap();
        let once = natives_first(&plain).unwrap();
        // Each page's start that is an archive of its own; the first is the whole.
        let end = entry_of(&once, NATIVE_END).expect("the file is there");
        let at = end.as_ptr_range().end as usize - once.as_ptr() as usize;
        assert!(at.is_multiple_of(4096), "what follows begins at {at}");
        let rest = names(&once[at..]);
        let kept: Vec<String> = names(&plain)
            .into_iter()
            .filter(|name| !is_native(name))
            .collect();
        assert_eq!(rest, kept, "the rest in its order, its directories with it");
        assert!(rest.contains(&"lib/drivers/MANIFEST".to_owned()));
        for (name, _, data) in files {
            assert_eq!(entry_of(&once, name), Some(data), "{name}");
        }
        assert!(natives_first(&once).unwrap() == once, "ordered again");
    }

    /// With `ninit` in the archive linuxd is behind the native programs, where a root kept in
    /// memory is made from, once and ordered again; a description that names a `ninit` which
    /// is not there is refused.
    #[test]
    fn linuxd_is_where_ninit_reads_it() {
        let files: [(&str, u32, &[u8]); 4] = [
            ("sbin/linuxd", 0o755, b"linux"),
            ("sbin/ninit", 0o755, b"ninit"),
            ("sbin/devmgr", 0o755, b"devmgr"),
            (DESCRIPTION, 0o644, b"a row of sbin/ninit"),
        ];
        let directories = ["sbin", "etc", "etc/ferrix"];
        let mut ordered = plain(&directories, &files).unwrap();
        for _ in 0..2 {
            ordered = natives_first(&ordered).unwrap();
            let end = entry_of(&ordered, NATIVE_END).expect("the file is there");
            let at = end.as_ptr_range().end as usize - ordered.as_ptr() as usize;
            let rest = &ordered[at..];
            assert_eq!(entry_of(rest, LINUXD), Some(&b"linux"[..]));
            assert_eq!(entry_of(rest, NINIT), None);
            assert_eq!(entry_of(rest, "sbin/devmgr"), None);
        }
        let without: Vec<_> = files.into_iter().filter(|file| file.0 != NINIT).collect();
        assert!(natives_first(&plain(&directories, &without).unwrap()).is_err());
    }

    #[test]
    fn the_archive_is_the_same_bytes_every_time() {
        assert_eq!(
            build(None, &[], None, &[]).unwrap(),
            build(None, &[], None, &[]).unwrap()
        );
        let program: &[u8] = b"\x7fELF not really";
        assert_eq!(
            build_with(Some(program), &[]).unwrap(),
            build_with(Some(program), &[]).unwrap()
        );
    }

    #[test]
    fn a_program_goes_in_bin_with_its_applets_beside_it() {
        let program: &[u8] = b"\x7fELF not really";
        let bytes = build_with(Some(program), &[]).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        assert_eq!(archive.find(PROGRAM_PATH).unwrap().unwrap().data, program);
        for applet in APPLETS {
            let link = archive.find(&format!("bin/{applet}")).unwrap().unwrap();
            assert_eq!(link.symlink_target(), Some("busybox"), "bin/{applet}");
        }
        let in_bin = archive
            .entries()
            .map(|entry| entry.unwrap().name)
            .filter(|name| name.starts_with("bin/"))
            .count();
        assert_eq!(
            in_bin,
            APPLETS.len() + 1,
            "the program and one link per applet"
        );
        assert!(
            archive
                .entries()
                .all(|entry| ferrix_cpio::is_safe_path(entry.unwrap().name)),
            "every applet name joins to /bin without escaping it"
        );
    }

    #[test]
    fn zinc_goes_in_bin_as_zinc_and_zsh_whether_or_not_a_program_is_beside_it() {
        let with = build_with_shell(Some(b"program"), &[], Some(b"shell"), &[], &[]).unwrap();
        let without_program = build_with_shell(None, &[], Some(b"shell"), &[], &[]).unwrap();
        let without_either = build_with_shell(None, &[], None, &[], &[]).unwrap();
        for archive in [&with, &without_program] {
            assert!(
                archive
                    .windows(ZINC_PATH.len())
                    .any(|w| w == ZINC_PATH.as_bytes()),
                "bin/zinc is in the archive whether or not a program is beside it"
            );
            assert!(
                archive.windows(b"bin/zsh".len()).any(|w| w == b"bin/zsh"),
                "bin/zsh links to it"
            );
        }
        assert!(
            !without_either
                .windows(ZINC_PATH.len())
                .any(|w| w == ZINC_PATH.as_bytes()),
            "without zinc's bytes the archive is the one the boot check reads"
        );
    }

    #[test]
    fn sh_is_zinc_when_zinc_is_there_and_busybox_when_it_is_not() {
        let with = build_with_shell(Some(b"program"), &[], Some(b"shell"), &[], &[]).unwrap();
        let archive = ferrix_cpio::Archive::new(&with);
        for name in ZINC_NAMES {
            assert_eq!(
                archive
                    .find(&format!("bin/{name}"))
                    .unwrap()
                    .unwrap_or_else(|| panic!("bin/{name} is linked"))
                    .symlink_target(),
                Some("zinc"),
                "bin/{name}"
            );
        }
        // busybox's own name for its own shell is still busybox's.
        assert_eq!(
            archive.find("bin/ash").unwrap().unwrap().symlink_target(),
            Some("busybox")
        );
        // And with no zinc in the image, `sh` is busybox's again, so an image
        // built for an architecture zinc is not compiled for still has one.
        let without = build_with_shell(Some(b"program"), &[], None, &[], &[]).unwrap();
        assert_eq!(
            ferrix_cpio::Archive::new(&without)
                .find("bin/sh")
                .unwrap()
                .unwrap()
                .symlink_target(),
            Some("busybox")
        );
    }

    #[test]
    fn uutils_owns_the_names_it_provides_and_busybox_keeps_the_rest() {
        let carried: Vec<(&str, Vec<u8>)> = FAMILY
            .iter()
            .map(|binary| (binary.name, binary.name.as_bytes().to_vec()))
            .collect();
        let with = build_with_shell(Some(b"program"), &[], None, &carried, &[]).unwrap();
        let archive = ferrix_cpio::Archive::new(&with);

        // Every program in the family is carried under its own name, and each
        // of its own links points at it.
        for binary in FAMILY {
            let path = format!("bin/{}", binary.name);
            let found = archive
                .find(&path)
                .unwrap()
                .unwrap_or_else(|| panic!("{path} is carried"));
            assert_eq!(found.data, binary.name.as_bytes());
            assert_eq!(found.mode & 0o777, 0o755, "{path} has to be runnable");
            for link in binary.links {
                assert_eq!(
                    archive
                        .find(&format!("bin/{link}"))
                        .unwrap()
                        .unwrap_or_else(|| panic!("bin/{link} is linked"))
                        .symlink_target(),
                    Some(binary.name),
                    "bin/{link}"
                );
            }
        }

        // Every name uutils provides is a link to it.
        for utility in ["ls", "cat", "uname", "wc"] {
            let link = archive
                .find(&format!("bin/{utility}"))
                .unwrap()
                .unwrap_or_else(|| panic!("{utility} is linked"));
            assert_eq!(link.symlink_target(), Some("coreutils"), "bin/{utility}");
        }

        // And a name it does not provide is still busybox's.
        for applet in ["sysctl", "fdisk", "top", "su", "ifconfig"] {
            assert!(
                !UTILITIES.contains(&applet),
                "{applet} is not uutils' to give"
            );
            assert_eq!(
                archive
                    .find(&format!("bin/{applet}"))
                    .unwrap()
                    .unwrap()
                    .symlink_target(),
                Some("busybox"),
                "bin/{applet}"
            );
        }

        // Without uutils the name is busybox's, so an image for an
        // architecture without it still has an `ls`.
        let no_uutils = build_with_shell(Some(b"program"), &[], None, &[], &[]).unwrap();
        assert_eq!(
            ferrix_cpio::Archive::new(&no_uutils)
                .find("bin/ls")
                .unwrap()
                .unwrap()
                .symlink_target(),
            Some("busybox")
        );

        // And without it the archive is the one it was, which is what keeps
        // the boot check's bytes the same.
        let without = build_with_shell(Some(b"program"), &[], None, &[], &[]).unwrap();
        assert!(
            ferrix_cpio::Archive::new(&without)
                .find("bin/coreutils")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn every_utility_name_is_a_name_and_they_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for utility in UTILITIES {
            assert!(seen.insert(utility), "{utility} is listed twice");
            assert!(!utility.is_empty() && !utility.contains('/'), "{utility}");
        }
        assert_eq!(seen.len(), 106, "coreutils 0.9.0 provides 106 utilities");
    }

    #[test]
    fn ports_go_at_their_paths_with_their_directories_made_once() {
        let files = [
            ports::File {
                path: "bin/curl".to_owned(),
                mode: 0o755,
                content: ports::Content::Bytes(b"curl".to_vec()),
            },
            ports::File {
                path: "etc/ssl/certs/ca-certificates.crt".to_owned(),
                mode: 0o644,
                content: ports::Content::Bytes(b"certificates".to_vec()),
            },
            ports::File {
                path: "bin/git".to_owned(),
                mode: 0o777,
                content: ports::Content::Link("../usr/bin/git".to_owned()),
            },
        ];
        let bytes = build_with_shell(Some(b"program"), &[], None, &[], &files).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        assert_eq!(archive.find("bin/curl").unwrap().unwrap().data, b"curl");
        let bundle = archive
            .find("etc/ssl/certs/ca-certificates.crt")
            .unwrap()
            .unwrap();
        assert_eq!(bundle.data, b"certificates");
        let git = archive.find("bin/git").unwrap().unwrap();
        assert_eq!(git.symlink_target(), Some("../usr/bin/git"));
        let names: Vec<&str> = archive.entries().map(|entry| entry.unwrap().name).collect();
        for directory in ["etc/ssl", "etc/ssl/certs"] {
            assert_eq!(
                names.iter().filter(|name| **name == directory).count(),
                1,
                "{directory} is made once"
            );
        }
        // A file named here is carried whether or not a shell is beside it.
        // It used not to be, and the reason given was that the boot check's
        // archive must not change -- but the boot check names no files at
        // all, so what kept its bytes the same was the empty list and never
        // the branch. `cargo xtask test-compositor` boots the compositor as
        // init with no busybox, and its clients have to be somewhere.
        let without = build_with_shell(None, &[], None, &[], &files).unwrap();
        assert_eq!(
            ferrix_cpio::Archive::new(&without)
                .find("bin/curl")
                .unwrap()
                .unwrap()
                .data,
            b"curl"
        );
    }

    #[test]
    fn without_a_program_bin_is_empty() {
        let bytes = build(None, &[], None, &[]).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        assert!(archive.find(PROGRAM_PATH).unwrap().is_none());
        assert!(
            archive
                .entries()
                .all(|entry| !entry.unwrap().name.starts_with("bin/")),
            "without --init there is nothing in /bin"
        );
    }

    #[test]
    fn native_programs_go_in_sbin_and_only_when_there_are_some() {
        let natives = [native::Built {
            name: "channel-echo",
            directory: native::DIRECTORY,
            bytes: b"\x7fELF native".to_vec(),
        }];
        let bytes = build_with(None, &natives).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        let entry = archive.find("sbin/channel-echo").unwrap().unwrap();
        assert_eq!(entry.data, b"\x7fELF native");
        assert!(
            archive.find("sbin").unwrap().is_some(),
            "its directory is made"
        );
        assert!(
            build(None, &[], None, &[])
                .unwrap()
                .windows(4)
                .all(|window| window != b"sbin"),
            "an archive without native programs has no /sbin"
        );
    }

    #[test]
    fn the_applets_are_the_ones_a_shell_needs_and_collide_with_nothing() {
        for needed in [
            "sh", "ash", "ls", "cat", "mkdir", "uname", "echo", "[", "[[",
        ] {
            assert!(APPLETS.contains(&needed), "{needed} is missing");
        }
        assert!(
            APPLETS.windows(2).all(|pair| pair[0] < pair[1]),
            "APPLETS is sorted and has no name twice"
        );
        for applet in APPLETS {
            assert!(
                !applet.is_empty() && !applet.contains('/') && *applet != "." && *applet != "..",
                "{applet:?} is not a name in /bin"
            );
            assert_ne!(
                format!("bin/{applet}"),
                PROGRAM_PATH,
                "a link must not replace the program"
            );
        }
    }

    #[test]
    fn the_archive_reads_back_with_the_kernels_own_reader() {
        let bytes = build(None, &[], None, &[]).unwrap();
        let archive = ferrix_cpio::Archive::new(&bytes);
        let names: Vec<&str> = archive.entries().map(|entry| entry.unwrap().name).collect();
        assert_eq!(names.first(), Some(&"."));
        assert!(names.contains(&"tmp"));

        let marker = archive.find(MARKER_PATH).unwrap().unwrap();
        assert!(marker.data.is_empty(), "the data belongs on the last link");
        assert_eq!(marker.nlink, 2);
        let link = archive
            .find(&format!("{MARKER_PATH}.link"))
            .unwrap()
            .unwrap();
        assert_eq!(link.data, MARKER);
        assert_eq!(link.ino, marker.ino);

        let symlink = archive
            .find(&format!("{MARKER_PATH}.symlink"))
            .unwrap()
            .unwrap();
        assert_eq!(symlink.symlink_target(), Some("initramfs"));
        assert!(names.iter().all(|name| ferrix_cpio::is_safe_path(name)));
    }

    #[test]
    fn a_link_over_a_filled_directory_is_refused_and_replacements_are_not() {
        let mut archive = Newc::new();
        archive.directory("etc", 0o755).unwrap();
        archive.directory("etc/fonts", 0o755).unwrap();
        archive
            .file("etc/fonts/fonts.conf", 0o644, b"<fontconfig/>")
            .unwrap();
        let refused = archive.symlink("etc/fonts", "/data/etc/fonts").unwrap_err();
        assert!(
            refused.to_string().contains("etc/fonts/fonts.conf"),
            "the refusal names what is in the directory: {refused}"
        );

        // What the kernel can unpack stays allowed: a directory named twice,
        // a file written over a file, a link over an empty directory.
        let mut archive = Newc::new();
        archive.directory("etc", 0o755).unwrap();
        archive.directory("etc", 0o755).unwrap();
        archive
            .file(
                "etc/passwd",
                0o644,
                b"root:x:0:0::/root:/bin/sh
",
            )
            .unwrap();
        archive
            .file(
                "etc/passwd",
                0o644,
                b"root:x:0:0::/root:/bin/sh
",
            )
            .unwrap();
        archive.directory("usr", 0o755).unwrap();
        archive.symlink("lib64", "/data/usr/lib64").unwrap();
        assert!(archive.finish().is_ok());
    }
}
