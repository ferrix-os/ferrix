//! RV64 Linux file calls. No raw user pointer escapes the suspended slot.
use super::{Slot, byte, reg, write};
use crate::vfs::{DIR, Fs, LINK, REG, Result};
use alloc::{vec, vec::Vec};
impl Slot {
    pub(super) fn string(self, p: u64) -> Result<Vec<u8>> {
        let mut v = Vec::new();
        for i in 0..256 {
            let a = p.checked_add(i).ok_or(-14)?;
            let c = byte(self.range(a, 1, false).ok_or(-14)?);
            if c == 0 {
                return Ok(v);
            }
            v.push(c)
        }
        Err(-36)
    }
    fn out(self, p: u64, n: usize) -> Result<usize> {
        self.range(p, n as u64, true).ok_or(-14)
    }
    fn put(self, p: u64, src: &[u8]) -> Result<i64> {
        let dst = self.out(p, src.len())?;
        // SAFETY: validated user destination, disjoint owned kernel source.
        unsafe { (dst as *mut u8).copy_from_nonoverlapping(src.as_ptr(), src.len()) }
        Ok(src.len() as i64)
    }
    pub(super) fn base(self, fs: &Fs, at: u64, p: &[u8]) -> Result<usize> {
        let t = &fs.ctx[self.0];
        if p.starts_with(b"/") {
            Ok(0)
        } else if at as i32 == -100 {
            Ok(t.cwd)
        } else {
            Ok(t.fd(at)?.node)
        }
    }
    pub(super) fn args(self, p: u64) -> Result<Vec<Vec<u8>>> {
        let mut args = Vec::new();
        if p == 0 {
            return Ok(args);
        }
        if p & 7 != 0 {
            return Err(-14);
        }
        for i in 0..20 {
            let x = reg(self
                .range(p.checked_add(i * 8).ok_or(-14)?, 8, false)
                .ok_or(-14)?);
            if x == 0 {
                return Ok(args);
            }
            args.push(self.string(x)?)
        }
        Err(-7)
    }
}
pub(super) fn call(s: Slot, fs: &mut Fs, output: &mut Vec<u8>) -> Result<i64> {
    let t = s.0;
    let [a, b, c, d, e] = [10, 11, 12, 13, 14].map(|i| s.get(i));
    let nr = s.get(17);
    let cwd = fs.ctx[t].cwd;
    match nr {
        17 => {
            let path = fs.pwd(cwd);
            if b < path.len() as u64 {
                return Err(-34);
            }
            s.put(a, &path)
        }
        23 => fs.ctx[t].dup(a, 0, false, false),
        24 if c & !0x80000 == 0 => fs.ctx[t].dup(a, b, true, c != 0),
        25 => fs.ctx[t].fcntl(a, b, c),
        29 => {
            fs.ctx[t].fd(a)?;
            Err(-25)
        }
        49 => {
            let i = fs.walk(cwd, &s.string(a)?, true)?;
            if fs.nodes[i].kind() != DIR {
                return Err(-20);
            }
            fs.ctx[t].cwd = i;
            Ok(0)
        }
        34 | 35 | 38 | 48 | 56 | 78 | 79 | 80 | 276 | 439 => {
            let p = if nr == 80 { vec![] } else { s.string(b)? };
            let start = if nr == 80 { cwd } else { s.base(fs, a, &p)? };
            match nr {
                34 => {
                    fs.create(start, &p, DIR | (c as u32 & 0o755), &[])?;
                    Ok(0)
                }
                35 if c == 0 || c == 512 => fs.unlink(start, &p, c != 0),
                38 | 276 if nr == 38 || e <= 1 => {
                    let dest = s.string(d)?;
                    fs.rename(start, &p, s.base(fs, c, &dest)?, &dest)
                }
                48 | 439 => {
                    let i = fs.walk(start, &p, true)?;
                    if c & !7 != 0 {
                        return Err(-22);
                    }
                    if c & 1 != 0 && fs.nodes[i].mode & 0o111 == 0 {
                        return Err(-13);
                    }
                    Ok(0)
                }
                56 => fs.open(t, start, &p, c, d as u32),
                78 => {
                    let i = fs.walk(start, &p, false)?;
                    let node = &fs.nodes[i];
                    if node.kind() != LINK || d == 0 {
                        return Err(-22);
                    }
                    s.put(c, &node.data[..node.data.len().min(d as usize)])
                }
                79 | 80 => {
                    let i = if nr == 80 || (p.is_empty() && d & 0x1000 != 0) {
                        fs.ctx[t].fd(a)?.node
                    } else {
                        fs.walk(start, &p, d & 0x100 == 0)?
                    };
                    let node = &fs.nodes[i];
                    let mut st = [0u8; 128];
                    st[..8].copy_from_slice(&1u64.to_le_bytes());
                    st[8..16].copy_from_slice(&(i as u64 + 1).to_le_bytes());
                    st[16..20].copy_from_slice(&node.mode.to_le_bytes());
                    st[20] = 1;
                    st[48..56].copy_from_slice(&(fs.size(i) as u64).to_le_bytes());
                    st[56..60].copy_from_slice(&4096u32.to_le_bytes());
                    st[64..72].copy_from_slice(&(fs.size(i).div_ceil(512) as u64).to_le_bytes());
                    s.put(if nr == 80 { b } else { c }, &st)?;
                    Ok(0)
                }
                _ => Err(-22),
            }
        }
        36 => {
            let path = s.string(c)?;
            let target = s.string(a)?;
            if target.is_empty() {
                return Err(-2);
            }
            fs.create(s.base(fs, b, &path)?, &path, LINK | 0o777, &target)?;
            Ok(0)
        }
        57 => fs.ctx[t].close(a),
        // ash polls a single redirected descriptor before every read. Regular
        // files are immediately readable even at EOF. Never sleep in the kernel.
        73 if b == 1 && d == 0 => {
            if a & 3 != 0 {
                return Err(-22);
            }
            let p = s.out(a, 8)?;
            if c != 0 {
                s.range(c, 16, false).ok_or(-14)?;
            }
            // SAFETY: the aligned pollfd lies wholly in the suspended writable slot.
            let (fd, events) = unsafe {
                (
                    (p as *const i32).read_volatile(),
                    ((p + 4) as *const u16).read_volatile(),
                )
            };
            let ready = if fd < 0 {
                0
            } else {
                match fs.ctx[t].fd(fd as u64) {
                    Err(_) => 32,
                    Ok(f) if f.node == fs.console => events & 4,
                    Ok(_) => events & 5,
                }
            };
            if ready == 0 {
                return Err(-38);
            }
            unsafe { ((p + 6) as *mut u16).write_volatile(ready) }
            Ok(1)
        }
        62 => {
            let f = fs.ctx[t].fd(a)?;
            if fs.nodes[f.node].kind() != REG {
                return Err(-29);
            }
            let base = match c {
                0 => 0,
                1 => f.pos.get(),
                2 => fs.size(f.node),
                _ => return Err(-22),
            };
            let x = (base as i64)
                .checked_add(b as i64)
                .filter(|x| *x >= 0)
                .ok_or(-22)?;
            f.pos.set(x as usize);
            Ok(x)
        }
        61 | 63 | 64 | 65 | 66 => {
            let f = fs.ctx[t].fd(a)?.clone();
            let reading = nr == 61 || nr == 63 || nr == 65;
            let mut parts = [(b, c); 8];
            let count = if nr >= 65 {
                if c > 8 || b & 7 != 0 {
                    return Err(-22);
                }
                if c == 0 {
                    return Ok(0);
                }
                let addr = s.range(b, c * 16, false).ok_or(-14)?;
                for (i, pair) in parts.iter_mut().take(c as usize).enumerate() {
                    *pair = (reg(addr + i * 16), reg(addr + i * 16 + 8))
                }
                c as usize
            } else {
                1
            };
            for &(p, n) in &parts[..count] {
                if n != 0 {
                    s.range(p, n, reading).ok_or(-14)?;
                }
            }
            let mut total = 0;
            for &(p, n) in &parts[..count] {
                if n == 0 {
                    continue;
                }
                let n = n as usize;
                let addr = s.at(p);
                // SAFETY: all vectors checked first. User is suspended, only one slice at a time.
                let done = if reading {
                    let dst = unsafe { core::slice::from_raw_parts_mut(addr as *mut u8, n) };
                    if nr == 61 {
                        fs.dents(&f, dst)?
                    } else {
                        fs.read(&f, dst)?
                    }
                } else {
                    let src = unsafe { core::slice::from_raw_parts(addr as *const u8, n) };
                    if f.node == fs.console {
                        if n > 4096 || output.len() + n > 8192 {
                            return Err(-27);
                        }
                        if a == 1 {
                            output.extend_from_slice(src)
                        }
                        for &ch in src {
                            while reg(0x2000) != 0 {}
                            write(0x2000, ch as u64)
                        }
                        n
                    } else {
                        fs.write(&f, src)?
                    }
                };
                total += done;
                if done < n {
                    break;
                }
            }
            Ok(total as i64)
        }
        _ => Err(-38),
    }
}
