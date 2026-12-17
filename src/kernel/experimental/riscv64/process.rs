//! Two fixed slots. The peer is parked and the dispatcher masks interrupts
//! throughout each transition. No thread can change a validated argument.
use super::{
    PHYSMAP_BASE, memory, reg,
    riscv64::{mtval, root},
    serial, write,
};
use ferrix_elf::{Class, Elf};
use ferrix_ustack::{Spec, Width};
use sha2::{Digest, Sha256};
include!(concat!(env!("BOARD_BUILD"), "/params.rs"));
type Check<T = ()> = Result<T, &'static str>;
const BASE: usize = PHYSMAP_BASE as usize;

const TOP: u64 = 0x100000;

const PARENT: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/parent.elf"));
const CHILD: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/child.elf"));
const OUTPUT: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/expected.txt"));
unsafe extern "C" {
    fn dispatch(frame: usize, cycles: u64) -> u64;
}
pub fn verify(image: &[u8]) -> Check {
    if image.len() != N || Sha256::digest(image)[..] != HASH {
        return Err("initrd digest");
    }
    serial("initrd SHA256 verified\r\n");
    Ok(())
}

#[derive(Clone, Copy)]
struct Slot(usize, bool);
impl Slot {
    fn frame(self) -> usize {
        BASE + 0x5800 + (self.0 << 9)
    }
    fn at(self, v: u64) -> usize {
        BASE + 0x900000 + (self.0 << 20) + v as usize
    }
    fn range(self, v: u64, n: u64, w: bool) -> Option<usize> {
        let end = v.checked_add(n)?;
        let text = v >= 0x10000 && !w;
        let ok = if self.1 {
            ((text || v >= DATA) && end <= 0xdf000) || v >= 0xe0000
        } else {
            (text && end <= 0x11000) || v >= 0xff000
        };
        (ok && end <= TOP).then(|| self.at(v))
    }
    fn get(self, r: usize) -> u64 {
        if r == 0 { 0 } else { reg(self.frame() + r * 8) }
    }
    fn set(self, r: usize, x: u64) {
        if r != 0 {
            write(self.frame() + r * 8, x)
        }
    }
    fn load(self, b: &[u8]) -> Check {
        let name: &[u8] = if self.0 == 0 { b"/parent" } else { b"/child" };
        self.install(b, &[name], &[])
    }
    fn install(self, b: &[u8], args: &[&[u8]], env: &[&[u8]]) -> Check {
        let elf = Elf::parse(b).map_err(|_| "parse")?;
        elf.check_machine(243).map_err(|_| "machine")?;
        elf.check_fixed_address().map_err(|_| "static")?;
        elf.validate_segments().map_err(|_| "segments")?;
        let entry = elf.entry();
        let phnum = if self.1 { 4 } else { 1 };
        if elf.class() != Class::Elf64
            || elf.interpreter().is_some()
            || elf.segments().count() != phnum
            || elf.loadable().count() != 1 + self.1 as usize
            || b.get(32..40) != Some(&64u64.to_le_bytes())
            || entry & 3 != 0
        {
            return Err("ELF shape");
        }
        let split = if self.1 { DATA } else { 0x11000 };
        for (i, s) in elf.loadable().enumerate() {
            if s.align != 4096
                || s.filesz == 0
                || if i == 0 {
                    s.vaddr != 0x10000
                        || s.offset != 0
                        || s.flags != 5
                        || s.memsz > split - 0x10000
                        || entry < 0x10000 + 64 + 56 * phnum as u64
                        || entry > 0x10000 + s.filesz - 4
                } else {
                    s.vaddr != DATA
                        || s.offset != DATA - 0x10000
                        || s.flags != 6
                        || s.memsz > HEAP - DATA
                }
            {
                return Err("ELF map");
            }
        }
        // Build on a scratch page before committing the replacement.
        // SAFETY: private scratch frame at unmapped VA zero.
        let stack = unsafe { core::slice::from_raw_parts_mut((BASE + 0x900000) as *mut u8, 4096) };
        stack.fill(0);
        let sp = ferrix_ustack::build(
            &Spec {
                args,
                env,
                auxv: &[
                    (3, 0x10040),
                    (4, 56),
                    (5, phnum as u64),
                    (6, 4096),
                    (9, entry),
                    (17, 100),
                ],
                random: [0; 16],
                exec_fn: args[0],
                platform: Some(b"riscv64"),
                width: Width::Bits64,
            },
            TOP,
            stack,
        )
        .map_err(|_| "stack")?
        .sp;
        if sp & 15 != 0 || !(0xff000..TOP).contains(&sp) {
            return Err("SP");
        }
        if self.1 {
            zero(self.at(0x10000), 0xf0000)
        } else {
            zero(self.at(0x10000), 4096)
        }
        for s in elf.loadable() {
            // SAFETY: validated non-overlapping owned segments, inactive root.
            unsafe {
                (self.at(s.vaddr) as *mut u8)
                    .copy_from_nonoverlapping(b.as_ptr().add(s.offset as usize), s.filesz as usize)
            }
        }
        copy(self.at(0xff000), BASE + 0x900000, 4096);
        zero(self.frame(), 320);
        write(self.frame(), entry);
        self.set(2, sp);
        self.set(35, 0x80);
        Ok(())
    }
    // Single thread, private memory, no other writers between the paired
    // instructions. Fail SC on lost reservations or an unexpected sequence.
    fn atomic(self, i: usize, pc: u64, res: &mut (u64, u64)) -> Check {
        if i & 0x707f != 0x202f {
            return Err("illegal");
        }
        let rs2 = (i >> 20) & 31;
        let rd = (i >> 7) & 31;
        let addr = self.get((i >> 15) & 31);
        let p = self
            .range(addr, 4, true)
            .filter(|a| a & 3 == 0)
            .ok_or("LR address")?;
        // SAFETY: suspended private writable word, natural alignment checked.
        unsafe {
            match i >> 27 {
                2 if rs2 == 0 => {
                    self.set(rd, (p as *const i32).read_volatile() as u64);
                    *res = (addr, pc + 8);
                }
                3 => {
                    let ok = *res == (addr, pc);
                    if ok {
                        (p as *mut u32).write_volatile(self.get(rs2) as u32)
                    }
                    self.set(rd, (!ok) as u64);
                    *res = (0, 0)
                }
                _ => return Err("atomic"),
            }
        }
        Ok(())
    }
}
fn zero(dst: usize, n: usize) {
    for i in (0..n).step_by(8) {
        write(dst + i, 0)
    }
}
fn copy(dst: usize, src: usize, n: usize) {
    for i in (0..n).step_by(8) {
        write(dst + i, reg(src + i))
    }
}
fn byte(p: usize) -> u8 {
    // SAFETY: callers check the whole user range before reading.
    unsafe { (p as *const u8).read_volatile() }
}

fn hex(n: u64) {
    for k in (0..8).rev() {
        while reg(0x2000) != 0 {}
        write(
            0x2000,
            b"0123456789abcdef"[((n >> (k * 4)) & 15) as usize] as u64,
        )
    }
    serial(" ")
}
fn output(s: Slot, fd: u64, p: u64, n: u64, vector: bool, out: &mut usize) -> i64 {
    if fd != 1 && fd != 2 {
        return -9;
    }
    if n == 0 {
        return 0;
    }
    let mut list = [(p, n); 4];
    let count = if vector {
        if n > 4 || p & 7 != 0 {
            return -22;
        }
        let Some(v) = s.range(p, n * 16, false) else {
            return -14;
        };
        for (i, item) in list.iter_mut().enumerate().take(n as usize) {
            *item = (reg(v + i * 16), reg(v + i * 16 + 8))
        }
        n as usize
    } else {
        1
    };
    let mut total = 0;
    for pair in &mut list[..count] {
        if pair.1 == 0 {
            continue;
        }
        let Some(src) = s.range(pair.0, pair.1, false) else {
            return -14;
        };
        pair.0 = src as u64;
        total += pair.1;
        if total > 4096 {
            return -22;
        }
    }
    for &(src, len) in &list[..count] {
        for i in 0..len {
            let c = byte((src + i) as usize);
            if fd == 1 {
                if OUTPUT.get(*out) != Some(&c) {
                    *out = OUTPUT.len() + 1
                } else {
                    *out += 1
                }
            }
            while reg(0x2000) != 0 {}
            write(0x2000, c as u64)
        }
    }
    total as i64
}
fn exec(s: Slot, p: u64, argv: u64, env: u64) -> Check<i64> {
    let Some(path) = s.range(p, 7, false) else {
        return Ok(-14);
    };
    if (0..7).any(|i| byte(path + i) != b"/child\0"[i]) {
        return Ok(-2);
    }
    let Some(args) = s.range(argv, 16, false) else {
        return Ok(-14);
    };
    if args & 7 != 0 || reg(args) != p || reg(args + 8) != 0 || env != 0 {
        return Ok(-22);
    }
    s.load(CHILD)?;
    Ok(0)
}
fn probe() -> Check {
    let parent = Slot(0, false);
    let child = Slot(1, false);
    parent.load(PARENT)?;
    if parent.range(0x10fff, 2, false).is_some() || parent.range(0xa10000, 1, false).is_some() {
        return Err("range");
    }
    let mut cur = parent;
    let mut pid = 1i64;
    let mut live = false;
    let mut zombie = None;
    let mut waiting = false;
    let mut ticks = 0;
    let mut waits = 0;

    let mut out = 0;

    for _ in 0..10000 {
        let f = cur.frame();
        root(5 + cur.0 as u64 * 8);
        // SAFETY: user register image belongs to one fixed slot and is never user writable.
        let cause = unsafe { dispatch(f, 135000) };
        root(0);
        let pc = reg(f);
        if cur.get(35) & 0x1888 != 0x80 || pc & 3 != 0 || !(0x10000..0x11000).contains(&pc) {
            return Err("origin");
        }
        if cause == 0x8000000000000007 {
            if live && !waiting {
                ticks |= 1 << cur.0;
                cur = if cur.0 == 0 { child } else { parent };
            }
            continue;
        }
        write(f, pc + 4);
        if cause != 8 {
            hex(cause);
            hex(pc);
            hex(mtval());
            return Err("trap");
        }

        let (a, b, c, d) = (cur.get(10), cur.get(11), cur.get(12), cur.get(13));
        let nr = cur.get(17);
        let result: i64 = match nr {
            64 | 66 => output(cur, a, b, c, nr == 66, &mut out),
            172 | 178 => {
                if cur.0 == 0 {
                    1
                } else {
                    pid
                }
            }
            173 => cur.0 as i64,
            174..=177 => 0,
            93 | 94 => {
                if cur.0 == 1 {
                    live = false;
                    zombie = Some((a & 255) << 8);
                    cur = parent;
                    continue;
                }
                if a == 0 && !live && zombie.is_none() && pid == 3 && waits == 3 && ticks == 3 {
                    serial("clone execve wait4: both slots preempted, exit 37 twice\r\n");
                    return Ok(());
                }
                hex(a);
                hex(waits);
                hex(ticks);
                return Err("exit");
            }
            220 => {
                if a != 17 || b != 0 {
                    -22
                } else if live || zombie.is_some() || cur.0 != 0 {
                    -11
                } else {
                    for v in [0x10000, 0xff000] {
                        copy(child.at(v), parent.at(v), 4096)
                    }
                    copy(child.frame(), parent.frame(), 320);
                    child.set(10, 0);
                    live = true;
                    pid += 1;
                    pid
                }
            }
            221 if cur.0 == 1 => exec(cur, a, b, c)?,
            260 => {
                if cur.0 != 0 || (a != pid as u64 && a != u64::MAX) || (!live && zombie.is_none()) {
                    -10
                } else if c != 0 || d != 0 {
                    -22
                } else if b != 0 && (b & 3 != 0 || cur.range(b, 4, true).is_none()) {
                    -14
                } else if let Some(status) = zombie.take() {
                    if b != 0 {
                        // SAFETY: validated four writable aligned bytes, parent suspended.
                        unsafe { (cur.at(b) as *mut u32).write_volatile(status as u32) }
                    }
                    waits |= if waiting { 1 } else { 2 };
                    waiting = false;
                    pid
                } else {
                    waiting = true;
                    write(f, pc);
                    cur = child;
                    continue;
                }
            }
            _ => -38,
        };
        cur.set(10, result as u64)
    }
    Err("process timeout")
}
#[path = "files.rs"]
mod files;
use crate::vfs::{APPS, Fs};
use alloc::vec::Vec;
const TMP: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/tmp.txt"));
const EXPECTED: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/tmp-expected.txt"));
const MAPS: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/maps"));
fn start_child(s: Slot, fs: &mut Fs) -> Result<&'static [u8], i64> {
    let path = s.string(s.get(10))?;
    let inode = fs.walk(fs.ctx[1].cwd, &path, true)?;
    if !fs.is_exe(inode) {
        return Err(-13);
    }
    let args = s.args(s.get(11))?;
    let env = s.args(s.get(12))?;
    let argv: Vec<&[u8]> = args.iter().map(Vec::as_slice).collect();
    let envp: Vec<&[u8]> = env.iter().map(Vec::as_slice).collect();
    let Some(name) = argv.first() else {
        return Err(-22);
    };
    let applet = APPS
        .into_iter()
        .find(|candidate| candidate == name)
        .ok_or(-8)?;
    s.install(fs.image, &argv, &envp).map_err(|_| -8)?;
    fs.ctx[1].exec();
    Ok(applet)
}
fn app(fs: &mut Fs, args: &[&[u8]], status: u64) -> Check {
    fs.reset();
    let parent = Slot(0, true);
    let child = Slot(1, true);
    parent.install(fs.image, args, &[b"PWD=/", b"PATH=/bin", b"HOME=/"])?;
    let mut cur = parent;
    let mut pid = 1i64;
    let mut live = false;
    let mut zombie = None;
    let mut waiting = false;
    let mut res = [(0, 0); 2];
    let mut output = Vec::new();
    let mut brk = [HEAP; 2];
    let mut high = [0xdf000u64; 2];
    let mut execs = Vec::new();
    let expected_children: &[&[u8]] = &[b"mkdir", b"mv", b"ln", b"cat", b"rm", b"rmdir"];
    let mut waits = 0;
    let mut exited = 0;
    let mut trace = Vec::new();
    for _ in 0..25000 {
        let t = cur.0;
        let f = cur.frame();
        root(7 + t as u64 * 8);
        // SAFETY: trusted frames, inactive peer and validated static ELF.
        let cause = unsafe { dispatch(f, 270000) };
        root(0);
        let pc = reg(f);
        if cur.get(35) & 0x1888 != 0x80 || pc & 3 != 0 || !(0x10000..DATA).contains(&pc) {
            hex(pc);
            return Err("app origin");
        }
        if cause == 0x8000000000000007 {
            if live && !waiting {
                cur = if t == 0 { child } else { parent }
            }
            continue;
        }
        write(f, pc + 4);
        if cause == 2 {
            cur.atomic(mtval() as usize, pc, &mut res[t])?;
            continue;
        }
        if cause != 8 {
            hex(cause);
            hex(pc);
            hex(mtval());
            return Err("app trap");
        }
        res[t] = (0, 0);
        let [a, b, c, d] = [10, 11, 12, 13].map(|i| cur.get(i));
        let nr = cur.get(17);
        let result = match nr {
            172 | 178 => {
                if t == 0 {
                    1
                } else {
                    pid
                }
            }
            173 => t as i64,
            174..=177 => 0,
            93 | 94 => {
                if t == 1 {
                    live = false;
                    zombie = Some((a & 255) << 8);
                    cur = parent;
                    if a == 0 {
                        exited += 1
                    }
                    fs.ctx[1] = fs.ctx[0].clone();
                    continue;
                }
                let valid = match status {
                    7 => output == OUTPUT,
                    0 if args[0] == b"ls" => {
                        let mut head = false;
                        let mut own = false;
                        let mut found = false;
                        let mut maps = false;
                        for line in output.split(|&v| v == 10) {
                            if line.ends_with(b":") {
                                head = line == b"/proc:";
                                own = line == b"/proc/self:"
                            }
                            if head && line == b"self" {
                                found = true
                            }
                            if own && line == b"maps" {
                                maps = true
                            }
                        }
                        found && maps
                    }
                    0 => output == MAPS,
                    8 => {
                        output == EXPECTED
                            && execs == expected_children
                            && waits == 6
                            && exited == 6
                            && fs.clean()
                    }
                    _ => false,
                };
                if a != status || !valid || live || zombie.is_some() {
                    serial("\r\nstatus ");
                    hex(a);
                    hex(execs.len() as u64);
                    hex(waits as u64);
                    serial("\r\n");
                    for &(n, x, y, z, r) in &trace {
                        hex(n);
                        hex(x);
                        hex(y);
                        hex(z);
                        hex(r);
                        serial("\r\n")
                    }
                    return Err("VFS command");
                }
                return Ok(());
            }
            220 => {
                if a != 17 || b != 0 {
                    -22
                } else if live || zombie.is_some() || t != 0 {
                    -11
                } else {
                    // Copy all exposed pages. The unmapped guard is skipped.
                    copy(child.at(0x10000), parent.at(0x10000), 0xcf000);
                    copy(child.at(0xe0000), parent.at(0xe0000), 0x20000);
                    copy(child.frame(), parent.frame(), 320);
                    child.set(10, 0);
                    fs.ctx[1] = fs.ctx[0].clone();
                    brk[1] = brk[0];
                    high[1] = high[0];
                    res[1] = (0, 0);
                    live = true;
                    pid += 1;
                    pid
                }
            }
            221 if t == 1 => match start_child(cur, fs) {
                Ok(applet) => {
                    brk[1] = HEAP;
                    high[1] = 0xdf000;
                    execs.push(applet);
                    continue;
                }
                Err(err) => err,
            },
            260 => {
                if t != 0
                    || (a as i32 != pid as i32 && a as i32 != -1)
                    || (!live && zombie.is_none())
                {
                    -10
                } else if c & !1 != 0 || d != 0 {
                    -22
                } else if b != 0 && (b & 3 != 0 || cur.range(b, 4, true).is_none()) {
                    -14
                } else if let Some(code) = zombie.take() {
                    if b != 0 {
                        // SAFETY: checked status destination in the suspended parent.
                        unsafe { (cur.at(b) as *mut u32).write_volatile(code as u32) }
                    }
                    waits += 1;
                    waiting = false;
                    pid
                } else if c & 1 != 0 {
                    0
                } else {
                    waiting = true;
                    write(f, pc);
                    cur = child;
                    continue;
                }
            }
            214 => {
                if a >= HEAP && a <= high[t] {
                    brk[t] = a
                }
                brk[t] as i64
            }
            222 => {
                if a != 0 || b == 0 || b > 0xdf000 || c != 3 || d != 0x22 || cur.get(15) != 0 {
                    -22
                } else {
                    let len = (b + 4095) & !4095;
                    if len > high[t] - brk[t] {
                        -12
                    } else {
                        high[t] -= len;
                        high[t] as i64
                    }
                }
            }
            _ => files::call(cur, fs, &mut output).unwrap_or_else(|e| e),
        };
        if trace.len() == 16 {
            trace.remove(0);
        }
        trace.push((nr, a, b, c, result as u64));
        cur.set(10, result as u64)
    }
    Err("app timeout")
}
fn suite(bytes: &[u8]) -> Check {
    let mut fs = Fs::mount(bytes, MAPS).map_err(|_| "newc")?;
    serial("initrd mounted, /tmp /dev /proc ready\r\n");
    serial("BusyBox sh -c\r\n");
    app(
        &mut fs,
        &[
            b"sh",
            b"-c",
            include_bytes!(concat!(env!("BOARD_BUILD"), "/script.txt")),
        ],
        7,
    )?;
    serial("BusyBox exit 7, all seven lines matched\r\n");
    serial("command 0: ls -R /proc\r\n");
    app(&mut fs, &[b"ls", b"-R", b"/proc"], 0)?;
    serial("exit 0\r\ncommand 1: cat /proc/self/maps\r\n");
    app(&mut fs, &[b"cat", b"/proc/self/maps"], 0)?;
    serial("exit 0\r\ncommand 2: sh -c tmpfs\r\n");
    app(&mut fs, &[b"sh", b"-c", TMP], 8)?;
    serial("exit 8, six execs and waits passed\r\n");
    Ok(())
}
pub fn run(archive: &[u8]) -> Check {
    // One retained empty slab per class is part of the heap baseline.
    for n in ferrix_heap::CLASS_SIZES {
        core::hint::black_box(alloc::vec![0u8;n]);
    }
    let before = memory::available();
    let pages = 0x900..0xb00;
    let mut owned = 0;
    let result = (|| {
        for p in pages.clone() {
            memory::user_frame(p, true)?;
            owned += 1
        }
        probe()?;
        suite(archive)
    })();
    root(0);
    // SAFETY: both contexts inactive, peer parked.
    unsafe { super::init_traps() }
    for p in pages.take(owned) {
        zero(BASE + ((p as usize) << 12), 4096);
        memory::user_frame(p, false)?
    }
    if memory::available() != before {
        return Err("frame leak");
    }
    result
}
