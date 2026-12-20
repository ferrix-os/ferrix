//! Single-process RV64 exit test. The assembly switch restores all integer
//! registers from a private record, replacing sp before returning to Rust.
use super::{PHYSMAP_BASE, memory, reg, serial, write};
use ferrix_elf::{Class, Elf};
use ferrix_ustack::{Spec, Width};

const IMAGE: &[u8] = include_bytes!(concat!(env!("BOARD_BUILD"), "/user.elf"));
const TEXT: u64 = 0x10000;
const ANON: u64 = 0x20000;
const STACK: u64 = 0x30000;
const FRAME: usize = PHYSMAP_BASE as usize + 0x5e00;
type Check = Result<(), &'static str>;

unsafe extern "C" {
    fn dispatch(frame: usize, cycles: u64) -> u64;
}

use super::riscv64::{mtval, root};
fn validate(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let elf = Elf::parse(bytes).ok()?;
    elf.check_machine(243).ok()?;
    elf.check_fixed_address().ok()?;
    elf.validate_segments().ok()?;
    if elf.class() != Class::Elf64 || elf.interpreter().is_some() || elf.segments().count() != 1 {
        return None;
    }
    let s = elf.loadable().next()?;
    let entry = elf.entry();
    if s.vaddr != TEXT
        || s.offset != 0
        || s.align != 4096
        || s.flags != 5
        || s.filesz > s.memsz
        || s.memsz > 4096
        || entry < TEXT + 120
        || entry & 3 != 0
        || entry.checked_add(4)? > TEXT + s.filesz
    {
        return None;
    }
    Some((entry, s.data(bytes).ok()?))
}
fn page(p: usize) -> *mut u8 {
    (PHYSMAP_BASE as usize + (p << 12)) as *mut u8
}
fn clear(p: usize) {
    // SAFETY: callers own the entire page, no live aliases.
    unsafe { page(p).write_bytes(0, 4096) }
}
fn readable(addr: u64, n: u64, mapped: bool) -> Option<usize> {
    if n == 0 || n > 128 || (addr & 4095).checked_add(n)? > 4096 {
        return None;
    }
    let p = match addr & !4095 {
        TEXT => 0x830,
        STACK => 0x831,
        ANON if mapped => 0x832,
        _ => return None,
    };
    Some(page(p) as usize + (addr as usize & 4095))
}
fn output(fd: u64, addr: u64, n: u64, mapped: bool) -> u64 {
    if fd != 1 {
        return (-9i64) as u64;
    }
    let Some(src) = readable(addr, n, mapped) else {
        return (-14i64) as u64;
    };
    for off in 0..n as usize {
        // SAFETY: checked complete readable user range, process suspended.
        let byte = unsafe { ((src + off) as *const u8).read_volatile() };
        while reg(0x2000) != 0 {}
        write(0x2000, byte as u64);
    }
    n
}
fn execute(owned: &mut u64) -> Check {
    // Validate the bytes actually observed after relocation. A direct
    // include_bytes reference lets LTO precompute checks on the host.
    let mut snapshot = [0u8; IMAGE.len()];
    for (out, source) in snapshot.iter_mut().zip(IMAGE) {
        // SAFETY: immutable bytes in the sealed kernel window.
        *out = unsafe { core::ptr::read_volatile(source) };
    }
    let (entry, data) = validate(&snapshot).ok_or("user ELF")?;
    if validate(&snapshot[..64]).is_some()
        || readable(TEXT + 4095, 2, false).is_some()
        || readable(u64::MAX, 8, true).is_some()
        || readable(ANON, 1, false).is_some()
        || output(2, TEXT, 8, false) != (-9i64) as u64
    {
        return Err("user bounds");
    }
    for p in [0x830, 0x831] {
        memory::user_frame(p, true)?;
        *owned += 1;
        clear(p as usize);
    }
    // SAFETY: distinct claimed pages. The stack borrow ends before MRET.
    let start = unsafe {
        page(0x830).copy_from_nonoverlapping(data.as_ptr(), data.len());
        let stack = core::slice::from_raw_parts_mut(page(0x831), 4096);
        ferrix_ustack::build(
            &Spec {
                args: &[b"/init"],
                env: &[],
                auxv: &[(6, 4096), (9, entry)],
                random: [0; 16],
                exec_fn: b"/init",
                platform: Some(b"riscv64"),
                width: Width::Bits64,
            },
            STACK + 4096,
            stack,
        )
        .map_err(|_| "ustack")?
        .sp
    };
    if start & 15 != 0 || !(STACK..STACK + 4096).contains(&start) {
        return Err("user SP");
    }
    // Reuse only the retired stage 4/5 mailbox. The peer is parked.
    for o in (0..320).step_by(8) {
        write(FRAME + o, 0)
    }
    write(FRAME, entry);
    write(FRAME + 16, start);
    write(FRAME + 280, 0x80);
    root(1);
    let mut faults = 0;
    let mut denied = false;
    let mut wrote = false;
    for _ in 0..8 {
        // SAFETY: fixed trusted trap frame, masked scheduler context.
        let cause = unsafe { dispatch(FRAME, 270000) };
        let pc = reg(FRAME);
        if reg(FRAME + 280) & 0x1888 != 0x80 || pc < TEXT || pc >= TEXT + data.len() as u64 {
            return Err("user origin");
        }
        match cause {
            15 if mtval() == ANON && faults == 0 => {
                memory::user_frame(0x832, true)?;
                *owned += 1;
                clear(0x832);
                faults += 1;
                root(3); // retry the store with the original PC
            }
            8 => {
                let a0 = reg(FRAME + 80);
                let a1 = reg(FRAME + 88);
                let a2 = reg(FRAME + 96);
                match reg(FRAME + 136) {
                    64 if !wrote => {
                        let n = output(a0, a1, a2, faults == 1);
                        if !denied && n == (-14i64) as u64 && a1 == 0xffffffff80000000 {
                            denied = true
                        } else if denied && n == 23 {
                            wrote = true
                        } else {
                            return Err("user write");
                        }
                        write(FRAME + 80, n);
                        write(FRAME, pc + 4);
                    }
                    94 if a0 == 42 && wrote && denied && faults == 1 => return Ok(()),
                    _ => return Err("user syscall"),
                }
            }
            _ => return Err("user fault"),
        }
    }
    Err("user timeout")
}
pub fn run() -> Check {
    let before = memory::available();
    let mut owned = 0;
    let outcome = execute(&mut owned);
    root(0);
    // SAFETY: no active user context. Restore the original boot vector.
    unsafe { super::init_traps() }
    for p in 0x830..0x830 + owned {
        clear(p as usize);
        memory::user_frame(p, false)?;
    }
    if before != memory::available() {
        return Err("user frame leak");
    }
    outcome?;
    serial(
        "U-mode ELF: 1 demand fault, fd 1 wrote 23 bytes, exit_group(42), 3 frames returned\r\n",
    );
    Ok(())
}
