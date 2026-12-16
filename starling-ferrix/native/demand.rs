/// Compiled only into the isolated x86 KVM lab tree by demand-install.py.
pub mod demand {
    use super::Vmo;
    use crate::{mm, sched};
    use alloc::{sync::Arc, vec::Vec};
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    type Result<T> = core::result::Result<T, &'static str>;
    struct Leaf {
        hash: [u8; 32],
        cold: AtomicBool,
    }
    struct Store {
        vmo: Arc<Vmo>,
        owner: u32,
        leaves: Vec<Leaf>,
    }
    static STORE: ferrix_sync::Once<Store> = ferrix_sync::Once::new();
    static BUSY: AtomicBool = AtomicBool::new(false);
    static FAILED: AtomicBool = AtomicBool::new(false);
    static READS: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);
    struct Ticket;
    impl Drop for Ticket {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }
    fn digest(page: &[u8]) -> [u8; 32] {
        let mut sha = ferrix_sha256::Sha256::new();
        sha.update(page);
        sha.finish()
    }

    /// Detach eligible pages of the unique sealed boot image before mapping.
    /// Discard the unpublished object on any failure.
    pub fn prepare(v: &Arc<Vmo>, eligible: impl Fn(u64) -> bool) -> Result<()> {
        if STORE.get().is_some()
            || Arc::strong_count(v) != 1
            || Arc::weak_count(v) != 0
            || v.digest().is_none()
            || !v.mappers.lock().is_empty()
            || v.len_pages() > 16384
            || v.len_pages() == 0
            || v.kernel_view.load(Ordering::Acquire)
        {
            return Err("page source");
        }
        optical::probe(v.len_pages())?;
        let owner = crate::object::quota::charge_target();
        let mut leaves =
            crate::fallible::try_with_capacity(v.len_pages() as usize).map_err(|_| "hash table")?;
        let mut count = 0u64;
        for i in 0..v.len_pages() {
            let cold = eligible(i);
            let mut hash = [0; 32];
            if cold {
                let frame = {
                    let pages = v.pages.lock();
                    if !pages.sealed || !pages.held.is_empty() {
                        return Err("page held");
                    }
                    *pages.frames.get(&i).ok_or("page absent")?
                };
                if mm::frame_owner(frame) != owner
                    || mm::frame_references(frame) != 1
                    || mm::is_retired(frame)
                {
                    return Err("frame ownership");
                }
                // SAFETY: (FRAME) unique sealed image before publication. This
                // reference ends before removing the object's sole frame reference.
                hash = digest(unsafe {
                    core::slice::from_raw_parts(mm::direct_map(frame * 4096) as *const u8, 4096)
                });
                {
                    let mut pages = v.pages.lock();
                    if pages.frames.get(&i) != Some(&frame) || pages.frames.remove(i) != Some(frame)
                    {
                        return Err("detach");
                    }
                }
                let _ = mm::release_frame(frame);
                count += 1;
            }
            crate::fallible::push_within(
                &mut leaves,
                Leaf {
                    hash,
                    cold: AtomicBool::new(cold),
                },
            )
            .map_err(|_| "leaf")?;
        }
        let _ = STORE.call_once(|| Store {
            vmo: v.clone(),
            owner,
            leaves,
        });
        crate::println!(
            "  DEMAND detached={} freeKiB={}",
            count,
            mm::free_frames() * 4
        );
        Ok(())
    }

    pub(crate) fn target(v: &Vmo) -> bool {
        STORE
            .get()
            .is_some_and(|s| core::ptr::eq(v, Arc::as_ptr(&s.vmo)))
    }
    /// Record cumulative authenticated page fills when the count changes.
    pub fn report() {
        let n = READS.load(Ordering::Relaxed);
        if n != LAST.swap(n, Ordering::Relaxed) {
            crate::println!("  DEMAND reads={}", n);
        }
    }
    pub(crate) fn fill(v: &Vmo, i: u64) -> Result<()> {
        let store = STORE
            .get()
            .filter(|s| core::ptr::eq(v, Arc::as_ptr(&s.vmo)))
            .ok_or("identity")?;
        let leaf = store.leaves.get(i as usize).ok_or("range")?;
        if !leaf.cold.load(Ordering::Acquire) {
            return Ok(());
        }
        if !crate::arch::interrupts_enabled()
            || crate::irq::in_interrupt()
            || !sched::locks_here()
                .is_some_and(|(cpu, n, _)| n == 0 && sched::preemption_held(cpu) == 0)
        {
            return Err("nonblocking context");
        }
        let start = crate::timer::now_nanos();
        while BUSY
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            if crate::timer::now_nanos().saturating_sub(start) > 2_000_000_000 {
                return Err("busy");
            }
            sched::yield_now();
        }
        let _ticket = Ticket;
        if FAILED.load(Ordering::Acquire) {
            return Err("offline");
        }
        if !leaf.cold.load(Ordering::Acquire) {
            return Ok(());
        }
        let frame = mm::allocate_image_frame(store.owner).ok_or("quota")?;
        let result = (|| {
            // SAFETY: (FRAME) fresh exclusive frame, never mapped or shared until
            // all 4096 bytes have been transferred and authenticated.
            let page = unsafe {
                core::slice::from_raw_parts_mut(mm::direct_map(frame * 4096) as *mut u8, 4096)
            };
            page.fill(0);
            optical::page(i, page)?;
            if digest(page) != leaf.hash {
                return Err("hash mismatch");
            }
            let mut p = v.pages.lock();
            if !p.sealed
                || p.frames.contains_key(&i)
                || !leaf.cold.load(Ordering::Acquire)
                || mm::is_retired(frame)
            {
                return Err("state");
            }
            let _previous = p.frames.try_insert(i, frame).map_err(|_| "record")?;
            leaf.cold.store(false, Ordering::Release);
            let _ = READS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })();
        if result.is_err() {
            FAILED.store(true, Ordering::Release);
            let _ = mm::release_frame(frame);
        }
        result
    }
    // Private QEMU i440fx primary master only. No DMA or interrupt routing.
    // Use a read-only ATAPI medium because QEMU IDE hard drives require writes.
    mod optical {
        use crate::arch::x86_64::cpu;
        type Result<T> = core::result::Result<T, &'static str>;
        fn read(port: u16) -> u8 {
            // SAFETY: (DEVICE) lab PIIX primary task file, sole reader.
            unsafe { cpu::inb(port) }
        }
        fn write(port: u16, value: u8) {
            // SAFETY: (DEVICE) only the fixed primary master commands below.
            unsafe { cpu::outb(port, value) }
        }
        fn wait(data: bool) -> Result<()> {
            let start = crate::timer::now_nanos();
            for n in 0..200000 {
                let status = read(0x1f7);
                if status & 0x80 == 0 {
                    if status & 0x21 != 0 {
                        return Err("ATAPI error");
                    }
                    if (status & 8 != 0) == data {
                        return Ok(());
                    }
                }
                if n % 128 == 127 && crate::timer::now_nanos().saturating_sub(start) > 500_000_000 {
                    break;
                }
            }
            Err("ATAPI timeout")
        }
        fn receive(out: &mut [u8]) {
            // SAFETY: (DEVICE) bounded even-length resident buffers only. DRQ
            // covers exactly this many words. The x86 kernel enters with DF clear.
            unsafe {
                core::arch::asm!("rep insw",in("dx") 0x1f0u16,
                inout("rdi") out.as_mut_ptr()=>_,inout("rcx") out.len()/2=>_,
                options(nostack,preserves_flags));
            }
        }
        fn packet(cmd: [u8; 12], out: &mut [u8]) -> Result<()> {
            write(0x1f1, 0);
            write(0x1f4, out.len() as u8);
            write(0x1f5, (out.len() >> 8) as u8);
            write(0x1f7, 0xa0);
            wait(true)?;
            if read(0x1f2) & 3 != 1 {
                return Err("ATAPI packet");
            }
            for b in cmd.chunks_exact(2) {
                // SAFETY: (DEVICE) command phase, exactly six words.
                unsafe { cpu::outw(0x1f0, u16::from_le_bytes([b[0], b[1]])) };
            }
            wait(true)?;
            if read(0x1f2) & 3 != 2
                || usize::from(u16::from_le_bytes([read(0x1f4), read(0x1f5)])) != out.len()
            {
                return Err("ATAPI length");
            }
            receive(out);
            wait(false)?;
            if read(0x1f2) & 3 != 3 {
                return Err("ATAPI status");
            }
            Ok(())
        }
        pub(super) fn probe(pages: u64) -> Result<()> {
            if !crate::arch::x86_64::page_controller() {
                return Err("PIIX IDE");
            }
            write(0x3f6, 2);
            write(0x1f6, 0xa0);
            for _ in 0..4 {
                let _ = read(0x3f6);
            }
            write(0x1f7, 0xa1);
            wait(true)?;
            let mut id = [0; 512];
            receive(&mut id);
            wait(false)?;
            if u16::from_le_bytes([id[0], id[1]]) & 0xdf03 != 0x8500 {
                return Err("ATAPI type");
            }
            for w in id[20..40].chunks_exact_mut(2) {
                w.swap(0, 1);
            }
            if &id[20..40] != b"FXPAGE001           " {
                return Err("medium identity");
            }
            let mut cap = [0; 8];
            let query = [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            packet(query, &mut cap)?;
            if cap[..4] != ((pages * 2 - 1) as u32).to_be_bytes()
                || cap[4..] != 2048u32.to_be_bytes()
            {
                return Err("medium size");
            }
            Ok(())
        }
        pub(super) fn page(i: u64, out: &mut [u8]) -> Result<()> {
            if i >= 16384 || out.len() != 4096 {
                return Err("medium range");
            }
            let mut cmd = [0; 12];
            cmd[0] = 0x28;
            cmd[2..6].copy_from_slice(&((i * 2) as u32).to_be_bytes());
            cmd[8] = 2;
            packet(cmd, out)
        }
    }
}
