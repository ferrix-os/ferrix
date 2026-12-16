// Private x86 appliance only. No handle to this backing leaves the kernel.
struct LoadRun {
    start: u64,
    len: u64,
    offset: u64,
    bytes: u64,
    flags: u32,
}

pub(super) struct RestartImage {
    backing: alloc::sync::Arc<crate::user::vmo::Vmo>,
    runs: alloc::vec::Vec<LoadRun>,
    entry: u64,
    pub(super) charge: u64,
}

impl RestartImage {
    pub(super) fn stage(image: &[u8]) -> Result<Self, &'static str> {
        use crate::fallible;
        let pages = (image.len() as u64).div_ceil(PAGE_SIZE);
        if !cfg!(target_arch = "x86_64")
            || !(1..=16384).contains(&pages)
            || image.get(16..18) != Some(&[2, 0])
        {
            return Err("unsupported static image");
        }
        let mut segments = [None; MAX_SEGMENTS];
        let (elf, bias, entry) = plan(image, PIE_BASE, &mut segments).map_err(|_| "invalid ELF")?;
        no_page_writes_and_executes(&segments).map_err(|_| "W+X")?;
        let mut runs: alloc::vec::Vec<LoadRun> =
            fallible::try_with_capacity(16).map_err(|_| "image plan")?;
        let mut executable = false;
        for ph in elf.loadable() {
            let span = moved(&ph, bias).map_err(|_| "image span")?;
            let len = span.last - span.first;
            if bias != 0
                || ph.vaddr != span.first
                || page_down(ph.offset) != ph.offset
                || ph.memsz == 0
                || ph.filesz > ph.memsz
                || !matches!(ph.flags, 4 | 5 | 6)
                || runs.len() >= 16
                || runs
                    .iter()
                    .any(|r| r.start < span.last && span.first < r.start + r.len)
            {
                return Err("unsupported LOAD");
            }
            if ph.flags & PF_W == 0 {
                let end = ph.offset.checked_add(len).ok_or("image range")?;
                let tail = ph.offset.checked_add(ph.filesz).ok_or("image tail")?;
                if ph.filesz != ph.memsz
                    || !image
                        .get(tail as usize..end as usize)
                        .is_some_and(|pad| pad.iter().all(|&b| b == 0))
                {
                    return Err("nonzero image padding");
                }
                executable |=
                    ph.flags & PF_X != 0 && (ph.vaddr..ph.vaddr + ph.filesz).contains(&entry);
            }
            fallible::push_within(
                &mut runs,
                LoadRun {
                    start: span.first,
                    len,
                    offset: ph.offset,
                    bytes: ph.filesz,
                    flags: ph.flags,
                },
            )
            .map_err(|_| "LOAD count")?;
        }
        if !executable {
            return Err("image entry");
        }
        let backing = crate::user::vmo::Vmo::new_anonymous(pages).map_err(|_| "image VMO")?;
        for (i, page) in image.chunks(PAGE_SIZE as usize).enumerate() {
            backing
                .write_page(i as u64, 0, page)
                .map_err(|_| "image page")?;
        }
        Ok(Self {
            backing,
            runs,
            entry,
            charge: pages * PAGE_SIZE,
        })
    }

    pub(super) fn seal(&self) -> Result<(), &'static str> {
        let _ = self.backing.seal().map_err(|_| "image seal")?;
        Ok(())
    }

    pub(super) fn load(&self, space: &AddressSpace) -> Result<EntryPoint, &'static str> {
        use crate::user::space::Ceiling;
        if self.backing.digest().is_none() {
            return Err("unsealed image");
        }
        for r in &self.runs {
            if r.flags & PF_W == 0 {
                let flags = permissions(r.flags);
                let at = space
                    .map_by_handle(
                        Some(r.start),
                        r.len,
                        self.backing.clone(),
                        r.offset,
                        flags,
                        Ceiling::Handle {
                            write: false,
                            execute: flags.execute,
                        },
                    )
                    .map_err(|_| "image map")?;
                if at != r.start {
                    return Err("image placement");
                }
            } else {
                let _object_id = space
                    .map_anonymous(r.start, r.len, VmaFlags::READ_WRITE)
                    .map_err(|_| "data map")?;
                let mut scratch = [0; 1024];
                let mut i = 0;
                while i < r.bytes {
                    let pos = r.offset + i;
                    let n = (r.bytes - i).min(scratch.len() as u64) as usize;
                    self.backing
                        .read_page(
                            pos / PAGE_SIZE,
                            (pos % PAGE_SIZE) as usize,
                            &mut scratch[..n],
                        )
                        .map_err(|_| "data read")?;
                    uaccess::copy_to_user(space, r.start + i, &scratch[..n])
                        .map_err(|_| "data copy")?;
                    i += n as u64;
                }
            }
        }
        let stack = place_stack(space).map_err(|_| "image stack")?;
        Ok(EntryPoint {
            entry: self.entry,
            stack,
        })
    }
}
