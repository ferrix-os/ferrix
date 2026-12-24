//! Bounded, single-hart VFS for the experimental RV64 kernel.
//! Dentries hold inode indices. Open descriptions outlive removed names.
use alloc::{rc::Rc, vec, vec::Vec};
use core::cell::Cell;
use ferrix_cpio::Archive;

pub type Result<T> = core::result::Result<T, i64>;
pub const DIR: u32 = 0o040000;
pub const REG: u32 = 0o100000;
pub const LINK: u32 = 0o120000;
const DEV: u32 = 0o020000;
const FD_MAX: usize = 32;
const MAX_FILE: usize = 16384;
const MAX_NODES: usize = 64;
pub const APPS: [&[u8]; 8] = [
    b"sh", b"ls", b"cat", b"mkdir", b"mv", b"ln", b"rm", b"rmdir",
];
pub struct Node {
    parent: usize,
    name: Vec<u8>,
    pub mode: u32,
    pub data: Vec<u8>,
    ram: bool,
}
impl Node {
    pub fn kind(&self) -> u32 {
        self.mode & 0o170000
    }
}
#[derive(Clone)]
pub struct Fd {
    pub node: usize,
    pub pos: Rc<Cell<usize>>,
    pub flags: u64,
    pub clo: bool,
}
impl Fd {
    fn new(node: usize, flags: u64) -> Self {
        Self {
            node,
            pos: Rc::new(Cell::new(0)),
            flags: flags & (3 | 1024 | 0x10000),
            clo: flags & 0x80000 != 0,
        }
    }
}
#[derive(Clone)]
pub struct Table {
    pub cwd: usize,
    files: Vec<Option<Fd>>,
}
impl Table {
    pub fn fd(&self, n: u64) -> Result<&Fd> {
        self.files
            .get(n as usize)
            .and_then(Option::as_ref)
            .ok_or(-9)
    }
    pub fn close(&mut self, n: u64) -> Result<i64> {
        self.fd(n)?;
        self.files[n as usize] = None;
        Ok(0)
    }
    pub fn exec(&mut self) {
        for f in &mut self.files {
            if f.as_ref().is_some_and(|x| x.clo) {
                *f = None
            }
        }
    }
    fn vacant(&self, start: usize) -> Result<usize> {
        (start..FD_MAX)
            .find(|&i| self.files[i].is_none())
            .ok_or(-24)
    }
    pub fn dup(&mut self, n: u64, low: u64, exact: bool, clo: bool) -> Result<i64> {
        let mut f = self.fd(n)?.clone();
        if low >= FD_MAX as u64 {
            return Err(if exact { -9 } else { -22 });
        }
        if exact && n == low {
            return Err(-22);
        }
        let dst = if exact {
            low as usize
        } else {
            self.vacant(low as usize)?
        };
        f.clo = clo;
        self.files[dst] = Some(f);
        Ok(dst as i64)
    }
    pub fn fcntl(&mut self, n: u64, cmd: u64, arg: u64) -> Result<i64> {
        let f = self.fd(n)?;
        match cmd {
            0 | 1030 => self.dup(n, arg, false, cmd == 1030),
            1 => Ok(f.clo as i64),
            2 => {
                self.files[n as usize].as_mut().unwrap().clo = arg & 1 != 0;
                Ok(0)
            }
            3 => Ok(f.flags as i64),
            _ => Err(-22),
        }
    }
}
pub struct Fs<'a> {
    pub nodes: Vec<Node>,
    pub ctx: [Table; 2],
    pub image: &'a [u8],
    pub console: usize,
    null: usize,
    zero: usize,
    tmp: usize,
    exe: usize,
}
impl<'a> Fs<'a> {
    pub fn mount(bytes: &'a [u8], maps: &[u8]) -> Result<Self> {
        let blank = Table {
            cwd: 0,
            files: vec![None; FD_MAX],
        };
        let mut fs = Self {
            nodes: Vec::new(),
            ctx: [blank.clone(), blank],
            image: &[],
            console: 0,
            null: 0,
            zero: 0,
            tmp: 0,
            exe: 0,
        };
        fs.add(0, b"", DIR | 0o555, &[], false)?;
        // Only this flat, known newc layout is accepted. No extraction through links.
        let names = [
            "bin",
            "etc",
            "tmp",
            "proc",
            "dev",
            "etc/issue",
            "bin/busybox",
        ];
        let mut count = 0;
        let mut end = 0;
        for item in Archive::new(bytes).entries() {
            let e = item.map_err(|_| -22)?;
            if names.get(count) != Some(&e.name)
                || !e.is_safe_path()
                || e.nlink != 1
                || e.ino != count as u32 + 1
            {
                return Err(-22);
            }
            if count < 5 {
                if !e.is_dir() || !e.data.is_empty() {
                    return Err(-22);
                }
                fs.add(0, e.name.as_bytes(), e.mode, &[], count == 2)?;
            } else if count == 5 {
                if !e.is_file() || e.data != b"Ferrix RV64\n" {
                    return Err(-22);
                }
                fs.add(2, b"issue", e.mode, e.data, false)?;
            } else {
                if !e.is_file() || e.mode & 0o111 == 0 || e.data.is_empty() {
                    return Err(-22);
                }
                fs.image = e.data;
                fs.exe = fs.add(1, b"busybox", e.mode, &[], false)?;
            }
            let head = (end + 110 + e.name.len() + 1 + 3) & !3;
            let next = (head + e.data.len() + 3) & !3;
            if next > bytes.len()
                || bytes[end + 110 + e.name.len()..head]
                    .iter()
                    .chain(&bytes[head + e.data.len()..next])
                    .any(|&x| x != 0)
            {
                return Err(-22);
            }
            end = next;
            count += 1;
        }
        if count != 7
            || bytes.len() != end + 124
            || &bytes[end + 110..] != b"TRAILER!!!\0\0\0\0"
            || &bytes[end + 54..end + 62] != b"00000000"
        {
            return Err(-22);
        }
        fs.tmp = 3;
        for name in APPS {
            fs.add(1, name, LINK | 0o777, b"busybox", false)?;
        }
        let me = fs.add(4, b"self", DIR | 0o555, &[], false)?;
        fs.add(me, b"maps", REG | 0o444, maps, false)?;
        fs.add(me, b"exe", LINK | 0o777, b"/bin/busybox", false)?;
        fs.add(
            4,
            b"cpuinfo",
            REG | 0o444,
            b"processor\t: 0\nisa\t: rv64i\nprocessor\t: 1\nisa\t: rv64i\n",
            false,
        )?;
        fs.add(
            4,
            b"meminfo",
            REG | 0o444,
            b"MemTotal:       7808 kB\n",
            false,
        )?;
        fs.null = fs.add(5, b"null", DEV | 0o666, &[], false)?;
        fs.zero = fs.add(5, b"zero", DEV | 0o666, &[], false)?;
        fs.console = fs.add(5, b"console", DEV | 0o666, &[], false)?;
        fs.reset();
        Ok(fs)
    }
    pub fn reset(&mut self) {
        let f = Fd::new(self.console, 2);
        for t in &mut self.ctx {
            t.cwd = 0;
            t.files.fill(None)
        }
        self.ctx[0].files[..3].fill(Some(f));
    }
    fn add(
        &mut self,
        parent: usize,
        name: &[u8],
        mode: u32,
        data: &[u8],
        ram: bool,
    ) -> Result<usize> {
        if self.nodes.len() >= MAX_NODES {
            return Err(-28);
        }
        let n = self.nodes.len();
        self.nodes.push(Node {
            parent,
            name: name.to_vec(),
            mode,
            data: data.to_vec(),
            ram,
        });
        Ok(n)
    }
    fn child(&self, p: usize, name: &[u8]) -> Option<usize> {
        self.nodes
            .iter()
            .position(|v| v.parent == p && v.name == name)
    }
    pub fn walk(&self, mut dir: usize, path: &[u8], follow: bool) -> Result<usize> {
        if path.is_empty() {
            return Err(-2);
        }
        if path.len() > 255 {
            return Err(-36);
        }
        let mut rest = path.to_vec();
        let mut links = 0;
        while !rest.is_empty() {
            if rest[0] == b'/' {
                dir = 0
            }
            let mut parts = rest.split(|&b| b == b'/').filter(|s| !s.is_empty());
            let Some(name) = parts.next() else { break };
            if self.nodes[dir].kind() != DIR {
                return Err(-20);
            }
            let mut tail = Vec::new();
            for part in parts {
                if !tail.is_empty() {
                    tail.push(b'/')
                }
                tail.extend_from_slice(part)
            }
            if name == b".." {
                dir = self.nodes[dir].parent
            } else if name != b"." {
                let i = self.child(dir, name).ok_or(-2)?;
                if self.nodes[i].kind() == LINK
                    && (follow || !tail.is_empty() || path.ends_with(b"/"))
                {
                    links += 1;
                    if links > 8 {
                        return Err(-40);
                    }
                    let mut next = self.nodes[i].data.clone();
                    if !tail.is_empty() {
                        next.push(b'/');
                        next.extend_from_slice(&tail)
                    }
                    if next.len() > 255 {
                        return Err(-36);
                    }
                    rest = next;
                    continue;
                } else {
                    dir = i
                }
            }
            rest = tail
        }
        if path.ends_with(b"/") && self.nodes[dir].kind() != DIR {
            return Err(-20);
        }
        Ok(dir)
    }
    fn parent<'p>(&self, cwd: usize, path: &'p [u8]) -> Result<(usize, &'p [u8])> {
        let (p, name) = match path.iter().rposition(|&b| b == b'/') {
            None => (cwd, path),
            Some(i) => (self.walk(cwd, &path[..=i], true)?, &path[i + 1..]),
        };
        if name.is_empty() || name == b"." || name == b".." {
            return Err(-22);
        }
        if self.nodes[p].kind() != DIR {
            return Err(-20);
        }
        if !self.nodes[p].ram {
            return Err(-30);
        }
        Ok((p, name))
    }
    pub fn create(&mut self, cwd: usize, path: &[u8], mode: u32, content: &[u8]) -> Result<usize> {
        if self.walk(cwd, path, false).is_ok() {
            return Err(-17);
        }
        let mut path = path;
        if mode & 0o170000 == DIR {
            while path.len() > 1 && path.ends_with(b"/") {
                path = &path[..path.len() - 1]
            }
        }
        let (p, n) = self.parent(cwd, path)?;
        if self.child(p, n).is_some() {
            return Err(-17);
        }
        if content.len() > 255 {
            return Err(-36);
        }
        self.add(p, n, mode, content, true)
    }
    pub fn unlink(&mut self, cwd: usize, path: &[u8], dir: bool) -> Result<i64> {
        let (p, n) = self.parent(cwd, path)?;
        let i = self.child(p, n).ok_or(-2)?;
        if dir != (self.nodes[i].kind() == DIR) {
            return Err(if dir { -20 } else { -21 });
        }
        if dir
            && self
                .nodes
                .iter()
                .any(|v| v.parent == i && !v.name.is_empty())
        {
            return Err(-39);
        }
        self.nodes[i].name.clear();
        Ok(0)
    }
    pub fn rename(&mut self, cwd: usize, path: &[u8], to: usize, new: &[u8]) -> Result<i64> {
        let (p, n) = self.parent(cwd, path)?;
        let i = self.child(p, n).ok_or(-2)?;
        let (dest, leaf) = self.parent(to, new)?;
        if self.nodes[i].kind() == DIR {
            return Err(-95);
        }
        if self.child(dest, leaf).is_some() {
            return Err(-17);
        }
        self.nodes[i].parent = dest;
        self.nodes[i].name = leaf.to_vec();
        Ok(0)
    }
    pub fn pwd(&self, mut i: usize) -> Vec<u8> {
        let mut s = vec![];
        while i != 0 {
            let n = &self.nodes[i];
            s.extend(n.name.iter().rev());
            s.push(b'/');
            i = n.parent
        }
        if s.is_empty() {
            s.push(b'/')
        }
        s.reverse();
        s.push(0);
        s
    }
    pub fn is_exe(&self, i: usize) -> bool {
        i == self.exe
    }
    pub fn clean(&self) -> bool {
        !self
            .nodes
            .iter()
            .any(|n| n.ram && !n.name.is_empty() && n.parent == self.tmp)
    }
    pub fn open(
        &mut self,
        t: usize,
        cwd: usize,
        path: &[u8],
        flags: u64,
        mode: u32,
    ) -> Result<i64> {
        let fd = self.ctx[t].vacant(0)?;
        let w = flags & 3 != 0;
        if flags & 3 == 3 {
            return Err(-22);
        }
        let i = match self.walk(cwd, path, flags & 0x20000 == 0) {
            Ok(i) => {
                if flags & 192 == 192 {
                    return Err(-17);
                }
                i
            }
            Err(-2) if flags & 64 != 0 && flags & 0x10000 == 0 => {
                self.create(cwd, path, REG | (mode & 0o755), &[])?
            }
            Err(e) => return Err(e),
        };
        let node = &mut self.nodes[i];
        if node.kind() == LINK {
            return Err(-40);
        }
        if flags & 0x10000 != 0 && node.kind() != DIR {
            return Err(-20);
        }
        if w && node.kind() == DIR {
            return Err(-21);
        }
        if w && !node.ram && node.kind() != DEV {
            return Err(-30);
        }
        if w && flags & 512 != 0 && node.kind() == REG {
            node.data.clear()
        }
        self.ctx[t].files[fd] = Some(Fd::new(i, flags));
        Ok(fd as i64)
    }
    pub fn size(&self, i: usize) -> usize {
        if self.is_exe(i) {
            self.image.len()
        } else {
            self.nodes[i].data.len()
        }
    }
    pub fn read(&self, f: &Fd, buf: &mut [u8]) -> Result<usize> {
        if f.flags & 3 == 1 {
            return Err(-9);
        }
        let n = &self.nodes[f.node];
        if n.kind() == DIR {
            return Err(-21);
        }
        if f.node == self.zero {
            buf.fill(0);
            return Ok(buf.len());
        }
        if f.node == self.console {
            return Err(-11);
        }
        let data = if self.is_exe(f.node) {
            self.image
        } else {
            &n.data
        };
        let pos = f.pos.get();
        let len = buf.len().min(data.len().saturating_sub(pos));
        if len > 0 {
            buf[..len].copy_from_slice(&data[pos..pos + len]);
            f.pos.set(pos + len)
        }
        Ok(len)
    }
    pub fn write(&mut self, f: &Fd, buf: &[u8]) -> Result<usize> {
        if f.flags & 3 == 0 {
            return Err(-9);
        }
        if f.node == self.null || f.node == self.zero {
            return Ok(buf.len());
        }
        let n = &mut self.nodes[f.node];
        if !n.ram || n.kind() != REG {
            return Err(-30);
        }
        let pos = if f.flags & 1024 != 0 {
            n.data.len()
        } else {
            f.pos.get()
        };
        if pos > MAX_FILE || buf.len() > MAX_FILE - pos {
            return Err(-27);
        }
        let end = pos + buf.len();
        if end > n.data.len() {
            n.data.resize(end, 0)
        }
        n.data[pos..end].copy_from_slice(buf);
        f.pos.set(end);
        Ok(buf.len())
    }
    pub fn dents(&self, f: &Fd, buf: &mut [u8]) -> Result<usize> {
        if self.nodes[f.node].kind() != DIR {
            return Err(-20);
        }
        let mut used = 0;
        for i in f.pos.get()..self.nodes.len() {
            let n = &self.nodes[i];
            if n.parent != f.node || n.name.is_empty() {
                continue;
            }
            let len = (20 + n.name.len() + 7) & !7;
            if used + len > buf.len() {
                if used == 0 {
                    return Err(-22);
                }
                break;
            }
            let dst = &mut buf[used..used + len];
            dst.fill(0);
            dst[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            dst[8..16].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            dst[16..18].copy_from_slice(&(len as u16).to_le_bytes());
            dst[18] = (n.mode >> 12) as u8;
            dst[19..19 + n.name.len()].copy_from_slice(&n.name);
            used += len;
            f.pos.set(i + 1)
        }
        Ok(used)
    }
}
