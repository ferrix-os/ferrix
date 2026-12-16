pub use crate::sys::fs::common::Dir;
use crate::{
    collections::BTreeMap,
    ffi::OsString,
    fs::TryLockError,
    io::{self, BorrowedCursor, ErrorKind as E, IoSlice, IoSliceMut, SeekFrom},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    sys::{
        time::{SystemTime, UNIX_EPOCH},
        unsupported,
    },
    time::Duration,
};
const LIMIT: u64 = 5 * 1024 * 1024;
type Visitor = unsafe extern "C" fn(*mut u8, *const u8, i32, i64, i32, i32, i64, i64) -> i32;
unsafe extern "C" {
    fn fx_catalog_scan(ctx: *mut u8, visit: Visitor) -> i32;
    fn fx_catalog_edit(op: i32, id: i64, p: *const u8, n: i32, flags: i32, time: i64) -> i32;
    fn fx_catalog_io(
        op: i32,
        id: i64,
        size: i32,
        offset: i32,
        p: *mut u8,
        n: i32,
        time: i64,
    ) -> i32;
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct FileType(bool);
impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0
    }
    pub fn is_file(&self) -> bool {
        !self.0
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FilePermissions(bool);
impl FilePermissions {
    pub fn readonly(&self) -> bool {
        self.0
    }
    pub fn set_readonly(&mut self, v: bool) {
        self.0 = v
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct FileTimes {
    modified: Option<SystemTime>,
}
impl FileTimes {
    pub fn set_modified(&mut self, t: SystemTime) {
        self.modified = Some(t)
    }
    pub fn set_accessed(&mut self, _: SystemTime) {}
}
#[derive(Clone, Copy, Debug)]
pub struct FileAttr {
    dir: bool,
    ro: bool,
    stamp: i64,
    len: u64,
}
impl FileAttr {
    pub fn size(&self) -> u64 {
        self.len
    }
    pub fn file_type(&self) -> FileType {
        FileType(self.dir)
    }
    pub fn perm(&self) -> FilePermissions {
        FilePermissions(self.ro)
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        UNIX_EPOCH
            .checked_add_duration(&Duration::from_secs(self.stamp as u64))
            .ok_or_else(|| E::InvalidData.into())
    }
    pub fn created(&self) -> io::Result<SystemTime> {
        unsupported()
    }
    pub fn accessed(&self) -> io::Result<SystemTime> {
        unsupported()
    }
}
fn secs(t: SystemTime) -> i64 {
    t.sub_time(&UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}
fn now() -> i64 {
    secs(SystemTime::now())
}
fn norm(p: &Path) -> io::Result<String> {
    if p.as_os_str().is_empty() {
        return Err(E::NotFound.into());
    }
    let mut path = PathBuf::from("/");
    for c in p.components() {
        match c {
            Component::Normal(n) => path.push(n),
            Component::ParentDir => {
                path.pop();
            }
            Component::Prefix(_) => return Err(E::InvalidInput.into()),
            _ => (),
        }
    }
    let s = path.to_str().ok_or(E::InvalidInput)?;
    if s.len() > 4096 || s.as_bytes().contains(&0) {
        return Err(E::InvalidInput.into());
    }
    Ok(s.to_owned())
}
fn check(rc: i32) -> io::Result<()> {
    match rc {
        0 => Ok(()),
        13 => Err(E::StorageFull.into()),
        _ => Err(io::Error::other("Ferrix catalog I/O")),
    }
}
fn edit(op: i32, id: i64, name: &str, flag: bool, time: i64) -> io::Result<()> {
    check(unsafe { fx_catalog_edit(op, id, name.as_ptr(), name.len() as i32, flag as i32, time) })
}
fn tx(f: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    edit(6, 0, "", false, 0)?;
    let result = f().and_then(|_| edit(7, 0, "", false, 0));
    if result.is_err() {
        let _ = edit(8, 0, "", false, 0);
    }
    result
}
struct Node {
    attr: FileAttr,
    refs: usize,
    deleted: bool,
    locks: i32,
}
#[derive(Default)]
struct Fs {
    names: BTreeMap<String, i64>,
    nodes: BTreeMap<i64, Node>,
    last: i64,
}
static DISK: Mutex<Option<Fs>> = Mutex::new(None);
unsafe extern "C" fn visit(
    ctx: *mut u8,
    p: *const u8,
    n: i32,
    id: i64,
    d: i32,
    r: i32,
    stamp: i64,
    len: i64,
) -> i32 {
    if n <= 0 || n > 4096 || len < 0 || len as u64 > LIMIT || id < 1 || stamp < 0 {
        return 11;
    }
    let fs = unsafe { &mut *ctx.cast::<Fs>() };
    let Ok(name) = crate::str::from_utf8(unsafe { crate::slice::from_raw_parts(p, n as usize) })
    else {
        return 11;
    };
    if norm(Path::new(name)).ok().as_deref() != Some(name) {
        return 11;
    }
    fs.insert(
        name,
        id,
        FileAttr {
            dir: d != 0,
            ro: r != 0,
            stamp,
            len: len as u64,
        },
    );
    0
}
fn with<T>(f: impl FnOnce(&mut Fs) -> io::Result<T>) -> io::Result<T> {
    let mut disk = DISK.lock().unwrap();
    if disk.is_none() {
        let mut fs = Fs::default();
        check(unsafe { fx_catalog_scan((&raw mut fs).cast(), visit) })?;
        if !fs.attr("/")?.dir {
            return Err(E::InvalidData.into());
        }
        *disk = Some(fs);
    }
    f(disk.as_mut().unwrap())
}
impl Fs {
    fn insert(&mut self, p: &str, id: i64, attr: FileAttr) {
        self.names.insert(p.to_owned(), id);
        self.nodes.insert(
            id,
            Node {
                attr,
                refs: 0,
                deleted: false,
                locks: 0,
            },
        );
        self.last = self.last.max(id);
    }
    fn id(&self, s: &str) -> io::Result<i64> {
        self.names.get(s).copied().ok_or_else(|| E::NotFound.into())
    }
    fn attr(&self, s: &str) -> io::Result<FileAttr> {
        Ok(self.nodes[&self.id(s)?].attr)
    }
    fn parent(&self, s: &str) -> io::Result<()> {
        let path = Path::new(s)
            .parent()
            .and_then(Path::to_str)
            .ok_or(E::PermissionDenied)?;
        let a = self.attr(path)?;
        if !a.dir {
            return Err(E::NotADirectory.into());
        }
        if a.ro {
            return Err(E::PermissionDenied.into());
        }
        Ok(())
    }
    fn make(&mut self, s: &str, dir: bool) -> io::Result<i64> {
        if self.names.contains_key(s) {
            return Err(E::AlreadyExists.into());
        }
        self.parent(s)?;
        let id = self.last.checked_add(1).ok_or(E::StorageFull)?;
        let stamp = now();
        edit(1, id, s, dir, stamp)?;
        self.insert(
            s,
            id,
            FileAttr {
                dir,
                ro: false,
                stamp,
                len: 0,
            },
        );
        Ok(id)
    }
    fn modify(
        &mut self,
        id: i64,
        perm: Option<FilePermissions>,
        times: FileTimes,
    ) -> io::Result<()> {
        let a = &mut self.nodes.get_mut(&id).unwrap().attr;
        let ro = perm.unwrap_or(a.perm()).0;
        let t = times.modified.map(secs).unwrap_or(a.stamp);
        edit(5, id, "", ro, t)?;
        a.ro = ro;
        a.stamp = t;
        Ok(())
    }
    fn forget(&mut self, s: &str) {
        let id = self.names.remove(s).unwrap();
        if self.nodes[&id].refs == 0 {
            self.nodes.remove(&id);
        } else {
            self.nodes.get_mut(&id).unwrap().deleted = true
        }
    }
    fn erase(&self, id: i64) -> io::Result<()> {
        edit(
            if self.nodes[&id].refs > 0 { 3 } else { 4 },
            id,
            "",
            false,
            0,
        )
    }
}
#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    read: bool,
    write: bool,
    append: bool,
    truncate: bool,
    create: bool,
    create_new: bool,
}
impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn read(&mut self, v: bool) {
        self.read = v
    }
    pub fn write(&mut self, v: bool) {
        self.write = v
    }
    pub fn append(&mut self, v: bool) {
        self.append = v
    }
    pub fn truncate(&mut self, v: bool) {
        self.truncate = v
    }
    pub fn create(&mut self, v: bool) {
        self.create = v
    }
    pub fn create_new(&mut self, v: bool) {
        self.create_new = v
    }
}
#[derive(Debug)]
struct Handle {
    id: i64,
    opts: OpenOptions,
    cursor: Mutex<u64>,
    lock: Mutex<i32>,
}
#[derive(Debug)]
pub struct File(Arc<Handle>);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = with(|fs| {
            let node = fs.nodes.get_mut(&self.id).unwrap();
            node.locks -= *self.lock.get_mut().unwrap();
            node.refs -= 1;
            if node.deleted && node.refs == 0 {
                fs.erase(self.id)?;
                fs.nodes.remove(&self.id);
            }
            Ok(())
        });
    }
}
fn store(id: i64, a: &mut FileAttr, size: u64, off: u64, data: &[u8]) -> io::Result<()> {
    if size > LIMIT {
        return Err(E::FileTooLarge.into());
    }
    let stamp = now();
    tx(|| {
        check(unsafe {
            fx_catalog_io(
                if data.is_empty() { 2 } else { 1 },
                id,
                size as i32,
                off as i32,
                data.as_ptr().cast_mut(),
                data.len() as i32,
                stamp,
            )
        })
    })?;
    a.len = size;
    a.stamp = stamp;
    Ok(())
}
impl File {
    pub fn open(path: &Path, o: &OpenOptions) -> io::Result<Self> {
        let name = norm(path)?;
        let write = o.write || o.append;
        if (!write && (!o.read || o.truncate || o.create || o.create_new))
            || (o.append && o.truncate && !o.create_new)
        {
            return Err(E::InvalidInput.into());
        }
        with(|fs| {
            let id = match fs.names.get(&name) {
                Some(_) if o.create_new => return Err(E::AlreadyExists.into()),
                Some(id) => *id,
                None if o.create || o.create_new => fs.make(&name, false)?,
                None => return Err(E::NotFound.into()),
            };
            let node = fs.nodes.get_mut(&id).unwrap();
            if node.attr.dir && write {
                return Err(E::IsADirectory.into());
            }
            if node.attr.ro && write {
                return Err(E::PermissionDenied.into());
            }
            if o.truncate && node.attr.len != 0 {
                store(id, &mut node.attr, 0, 0, &[])?
            }
            node.refs += 1;
            Ok(File(Arc::new(Handle {
                id,
                opts: o.clone(),
                cursor: Mutex::new(0),
                lock: Mutex::new(0),
            })))
        })
    }
    pub fn duplicate(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }
    pub fn file_attr(&self) -> io::Result<FileAttr> {
        with(|fs| Ok(fs.nodes[&self.0.id].attr))
    }
    pub fn size(&self) -> Option<io::Result<u64>> {
        Some(self.file_attr().map(|a| a.len))
    }
    pub fn tell(&self) -> io::Result<u64> {
        Ok(*self.0.cursor.lock().unwrap())
    }
    pub fn seek(&self, pos: SeekFrom) -> io::Result<u64> {
        let mut cur = self.0.cursor.lock().unwrap();
        *cur = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.file_attr()?.len.checked_add_signed(n),
            SeekFrom::Current(n) => cur.checked_add_signed(n),
        }
        .ok_or(E::InvalidInput)?;
        Ok(*cur)
    }
    pub fn read(&self, b: &mut [u8]) -> io::Result<usize> {
        if !self.0.opts.read {
            return Err(E::PermissionDenied.into());
        }
        let mut c = self.0.cursor.lock().unwrap();
        with(|fs| {
            let a = fs.nodes[&self.0.id].attr;
            if a.dir {
                return Err(E::IsADirectory.into());
            }
            let n = b.len().min(a.len.saturating_sub(*c) as usize);
            if n > 0 {
                check(unsafe {
                    fx_catalog_io(0, self.0.id, 0, *c as i32, b.as_mut_ptr(), n as i32, 0)
                })?;
                *c += n as u64;
            }
            Ok(n)
        })
    }
    pub fn write(&self, b: &[u8]) -> io::Result<usize> {
        if !(self.0.opts.write || self.0.opts.append) {
            return Err(E::PermissionDenied.into());
        }
        if b.is_empty() {
            return Ok(0);
        }
        let mut c = self.0.cursor.lock().unwrap();
        with(|fs| {
            let a = &mut fs.nodes.get_mut(&self.0.id).unwrap().attr;
            let at = if self.0.opts.append { a.len } else { *c };
            let end = at.checked_add(b.len() as u64).ok_or(E::FileTooLarge)?;
            store(self.0.id, a, end.max(a.len), at, b)?;
            *c = end;
            Ok(b.len())
        })
    }
    pub fn truncate(&self, n: u64) -> io::Result<()> {
        if !(self.0.opts.write || self.0.opts.append) {
            return Err(E::PermissionDenied.into());
        }
        with(|fs| {
            store(
                self.0.id,
                &mut fs.nodes.get_mut(&self.0.id).unwrap().attr,
                n,
                0,
                &[],
            )
        })
    }
    pub fn read_buf(&self, mut c: BorrowedCursor<'_, u8>) -> io::Result<()> {
        let n = self.read(c.ensure_init())?;
        c.advance_checked(n);
        Ok(())
    }
    pub fn read_vectored(&self, b: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
        match b.iter_mut().find(|i| !i.is_empty()) {
            Some(v) => self.read(v),
            None => Ok(0),
        }
    }
    pub fn write_vectored(&self, b: &[IoSlice<'_>]) -> io::Result<usize> {
        match b.iter().find(|i| !i.is_empty()) {
            Some(v) => self.write(v),
            None => Ok(0),
        }
    }
    pub fn is_read_vectored(&self) -> bool {
        false
    }
    pub fn is_write_vectored(&self) -> bool {
        false
    }
    pub fn flush(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn fsync(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn datasync(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn set_permissions(&self, p: FilePermissions) -> io::Result<()> {
        with(|fs| fs.modify(self.0.id, Some(p), FileTimes::default()))
    }
    pub fn set_times(&self, t: FileTimes) -> io::Result<()> {
        with(|fs| fs.modify(self.0.id, None, t))
    }
    fn change_lock(&self, new: i32) -> io::Result<()> {
        let mut held = self.0.lock.lock().unwrap();
        with(|fs| {
            let n = fs.nodes.get_mut(&self.0.id).unwrap();
            let others = n.locks - *held;
            if new != 0 && others != 0 && (others < 0 || new < 0) {
                return Err(E::WouldBlock.into());
            }
            n.locks = others + new;
            *held = new;
            Ok(())
        })
    }
    fn acquire(&self, v: i32) -> io::Result<()> {
        loop {
            match self.change_lock(v) {
                Err(e) if e.kind() == E::WouldBlock => crate::thread::yield_now(),
                r => return r,
            }
        }
    }
    pub fn lock(&self) -> io::Result<()> {
        self.acquire(-1)
    }
    pub fn lock_shared(&self) -> io::Result<()> {
        self.acquire(1)
    }
    pub fn unlock(&self) -> io::Result<()> {
        self.change_lock(0)
    }
    pub fn try_lock(&self) -> Result<(), TryLockError> {
        self.change_lock(-1).map_err(lock_err)
    }
    pub fn try_lock_shared(&self) -> Result<(), TryLockError> {
        self.change_lock(1).map_err(lock_err)
    }
}
fn lock_err(e: io::Error) -> TryLockError {
    if e.kind() == E::WouldBlock {
        TryLockError::WouldBlock
    } else {
        TryLockError::Error(e)
    }
}
#[derive(Debug)]
pub struct DirBuilder {}
impl DirBuilder {
    pub fn new() -> Self {
        Self {}
    }
    pub fn mkdir(&self, p: &Path) -> io::Result<()> {
        with(|fs| fs.make(&norm(p)?, true).map(|_| ()))
    }
}
#[derive(Debug)]
pub struct DirEntry(PathBuf);
impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.0.clone()
    }
    pub fn file_name(&self) -> OsString {
        self.0.file_name().unwrap().to_os_string()
    }
    pub fn metadata(&self) -> io::Result<FileAttr> {
        stat(&self.0)
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        self.metadata().map(|a| a.file_type())
    }
}
#[derive(Debug)]
pub struct ReadDir(crate::vec::IntoIter<DirEntry>);
impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(Ok)
    }
}
pub fn readdir(p: &Path) -> io::Result<ReadDir> {
    let s = norm(p)?;
    with(|fs| {
        if !fs.attr(&s)?.dir {
            return Err(E::NotADirectory.into());
        }
        let v: Vec<_> = fs
            .names
            .keys()
            .map(Path::new)
            .filter(|k| k.parent() == Some(Path::new(&s)))
            .map(|k| DirEntry(k.to_owned()))
            .collect();
        Ok(ReadDir(v.into_iter()))
    })
}
pub fn stat(p: &Path) -> io::Result<FileAttr> {
    with(|fs| fs.attr(&norm(p)?))
}
pub fn lstat(p: &Path) -> io::Result<FileAttr> {
    stat(p)
}
pub fn exists(p: &Path) -> io::Result<bool> {
    with(|fs| Ok(fs.names.contains_key(&norm(p)?)))
}
pub fn canonicalize(p: &Path) -> io::Result<PathBuf> {
    stat(p)?;
    Ok(norm(p)?.into())
}
pub fn set_perm(p: &Path, perm: FilePermissions) -> io::Result<()> {
    with(|fs| fs.modify(fs.id(&norm(p)?)?, Some(perm), FileTimes::default()))
}
pub fn set_times(p: &Path, t: FileTimes) -> io::Result<()> {
    with(|fs| fs.modify(fs.id(&norm(p)?)?, None, t))
}
pub fn set_perm_nofollow(p: &Path, perm: FilePermissions) -> io::Result<()> {
    set_perm(p, perm)
}
pub fn set_times_nofollow(p: &Path, t: FileTimes) -> io::Result<()> {
    set_times(p, t)
}
fn subtree(fs: &Fs, name: &str) -> Vec<String> {
    fs.names
        .keys()
        .filter(|s| Path::new(s).starts_with(name))
        .cloned()
        .collect()
}
fn remove(p: &Path, dir: bool, recursive: bool) -> io::Result<()> {
    let name = norm(p)?;
    with(|fs| {
        fs.parent(&name)?;
        if fs.attr(&name)?.dir != dir {
            return Err(if dir {
                E::NotADirectory
            } else {
                E::IsADirectory
            }
            .into());
        }
        let list = subtree(fs, &name);
        if list.len() > 1 && !recursive {
            return Err(E::DirectoryNotEmpty.into());
        }
        tx(|| {
            for k in &list {
                fs.erase(fs.id(k)?)?
            }
            Ok(())
        })?;
        for k in list {
            fs.forget(&k)
        }
        Ok(())
    })
}
pub fn unlink(p: &Path) -> io::Result<()> {
    remove(p, false, false)
}
pub fn rmdir(p: &Path) -> io::Result<()> {
    remove(p, true, false)
}
pub fn remove_dir_all(p: &Path) -> io::Result<()> {
    remove(p, true, true)
}
pub fn rename(a: &Path, b: &Path) -> io::Result<()> {
    let from = norm(a)?;
    let to = norm(b)?;
    with(|fs| {
        fs.parent(&from)?;
        fs.parent(&to)?;
        let attr = fs.attr(&from)?;
        if from == to {
            return Ok(());
        }
        if Path::new(&to).starts_with(&from) {
            return Err(E::InvalidInput.into());
        }
        let old = fs.names.get(&to).copied();
        if old.is_some() {
            if attr.dir != fs.attr(&to)?.dir {
                return Err(E::InvalidInput.into());
            }
            if subtree(fs, &to).len() > 1 {
                return Err(E::DirectoryNotEmpty.into());
            }
        }
        let changes: Vec<_> = subtree(fs, &from)
            .into_iter()
            .map(|k| {
                let dest = format!("{}{}", to, &k[from.len()..]);
                (k, dest)
            })
            .collect();
        tx(|| {
            if let Some(id) = old {
                fs.erase(id)?
            }
            for (k, dest) in &changes {
                if dest.len() > 4096 {
                    return Err(E::InvalidInput.into());
                }
                edit(2, fs.id(k)?, dest, false, 0)?;
            }
            Ok(())
        })?;
        if old.is_some() {
            fs.forget(&to)
        }
        for (k, dest) in changes {
            let id = fs.names.remove(&k).unwrap();
            fs.names.insert(dest, id);
        }
        Ok(())
    })
}
pub fn symlink(_: &Path, _: &Path) -> io::Result<()> {
    unsupported()
}
pub fn link(_: &Path, _: &Path) -> io::Result<()> {
    unsupported()
}
pub fn readlink(_: &Path) -> io::Result<PathBuf> {
    unsupported()
}
pub fn copy(a: &Path, b: &Path) -> io::Result<u64> {
    let mut src = crate::fs::File::open(a)?;
    let mut dst = crate::fs::File::create(b)?;
    let n = io::copy(&mut src, &mut dst)?;
    set_perm(b, stat(a)?.perm())?;
    Ok(n)
}
