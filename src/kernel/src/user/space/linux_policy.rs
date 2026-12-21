//! Linux layout, executable helper pages and shadow fault policy.
//! The lift and hybrid share these operations. Ring 0 receives placements.
use super::*;

impl Layout<'_> {
    /// [`AddressSpace::map_anywhere`] for a Linux process's `mmap`, under
    /// this layout: made in a neighbour's object where one qualifies
    /// (`L.user.242`), else in a new one. Answers where.
    ///
    /// # Errors
    ///
    /// As [`AddressSpace::map_anywhere`].
    pub fn map_anywhere_beside(
        &self,
        hint: Option<u64>,
        len: u64,
        flags: VmaFlags,
    ) -> Result<u64, SpaceError> {
        let space = self.space;
        if len == 0 {
            return Err(SpaceError::BadRange);
        }
        let mut inner = space.inner.lock();
        let at = inner
            .map
            .find_free(len, PAGE_SIZE, hint)
            .ok_or(SpaceError::OutOfMemory)?;
        if !is_user_address(at) || at.checked_add(len).is_none_or(|end| end > USER_VIRT_END) {
            return Err(SpaceError::NotUserRange(at));
        }
        let range = PageRange::from_len(at, len).map_err(|_| SpaceError::BadRange)?;
        match space.place_beside(&mut inner, range, flags) {
            Some((vmo, placed, retired)) => {
                drop(inner);
                space.retire_window(&vmo, retired);
                placed.map(|_| at)
            }
            None => space.map_fresh(&mut inner, range, flags).map(|_| at),
        }
    }
}

impl AddressSpace {
    /// Whether a program here may be given ids by a file: not while a handle
    /// names this space (`L.object.309`, ledger 5727 (1), 6256).
    pub fn raises_refused(&self) -> bool {
        self.handles.load(Ordering::SeqCst) != 0
    }

    /// [`AddressSpace::fill_file_page`] for the page at `address` alone, with
    /// no read-ahead after it: for the loader, which writes zeros into a
    /// writable segment's last file page itself, and must read that page of
    /// the program and no other (`syscall/load.rs`, `zero_tails`). The write's
    /// own fault then finds the page in the file's object and reads nothing.
    ///
    /// # Errors
    ///
    /// As [`AddressSpace::fill_file_page`].
    pub fn fill_file_page_alone(&self, address: u64) -> Result<(), SpaceError> {
        self.fill_file_pages(address, true)
    }

    /// Whether anyone reached in who may not.
    pub fn tainted(&self) -> bool {
        self.reach.load(Ordering::Acquire) & REACH_TAINTED != 0
    }

    /// Map the one page of `vmo` wherever there is room, to be read and run
    /// and never written: code the kernel gives every process with no data
    /// beside it. What ARMv7-A's signal return page is mapped with, as
    /// Linux's `sigpage`: the vDSO's placement, and none of its data page.
    /// Returns where it went.
    ///
    /// Like [`AddressSpace::map_shared_code`], the object is the kernel's,
    /// shared by every process, so the region is shared, `fork` keeps it where
    /// it was, `mprotect` and `mremap` refuse it, and a program may unmap it
    /// and loses only its own view.
    ///
    /// # Errors
    ///
    /// [`SpaceError::BadRange`] for an object that is not one page, and
    /// [`SpaceError::OutOfMemory`] if there is no room.
    pub fn map_code_page(&self, vmo: Arc<Vmo>) -> Result<u64, SpaceError> {
        if vmo.len_bytes() != PAGE_SIZE {
            return Err(SpaceError::BadRange);
        }
        let mut inner = self.inner.lock();
        let at = inner
            .map
            .find_free(PAGE_SIZE, PAGE_SIZE, None)
            .ok_or(SpaceError::OutOfMemory)?;
        if !is_user_address(at)
            || at
                .checked_add(PAGE_SIZE)
                .is_none_or(|end| end > USER_VIRT_END)
        {
            return Err(SpaceError::NotUserRange(at));
        }
        let range = PageRange::from_len(at, PAGE_SIZE).map_err(|_| SpaceError::BadRange)?;
        let id = inner.next_id;
        inner.next_id = inner.next_id.saturating_add(1);
        self.add_region(
            &mut inner,
            NewRegion {
                id,
                range,
                flags: VmaFlags {
                    shared: true,
                    execute: true,
                    ..VmaFlags::READ
                },
                backing: Backing::Anonymous { id, offset: 0 },
                sharing: Sharing::Shared,
            },
            vmo,
        )?;
        if fallible::insert(&mut inner.native, id, Ceiling::Kernel).is_err() {
            self.abandon_region(&mut inner, id, range);
            return Err(SpaceError::OutOfMemory);
        }
        Ok(at)
    }

    /// Map the two pages of `vmo`, ending at `end` if that is free and
    /// wherever there is room if it is not: the first to be read, the second
    /// to be read and run. What the Linux personality maps its vDSO with, a
    /// data page and the code that reads it. Returns where the second page
    /// went.
    ///
    /// The object is the kernel's, one for every process, so the region may
    /// never be written through: it is shared, so `fork` shares it rather
    /// than copying, and counted with the objects `vmo_map` puts here, which
    /// `mprotect` and `mremap` refuse and `madvise` takes no page out of. A
    /// program may unmap it, and loses only its own view.
    ///
    /// # Errors
    ///
    /// [`SpaceError::BadRange`] for an object that is not two pages, and
    /// [`SpaceError::OutOfMemory`] if there is no room.
    /// Where [`AddressSpace::map_shared_code`] or
    /// [`AddressSpace::map_code_page`] put `vmo` in this space: its first
    /// page's address, or `None` if it is not mapped here. How a signal's
    /// delivery finds the vDSO's return trampoline, or ARMv7-A's return page,
    /// which the space maps once at exec and a fork keeps where it was.
    pub fn shared_code_at(&self, vmo: &Arc<Vmo>) -> Option<u64> {
        let inner = self.inner.lock();
        let id = inner
            .objects
            .iter()
            .find_map(|(&id, object)| Arc::ptr_eq(object, vmo).then_some(id))?;
        inner.map.iter().find_map(|region| {
            matches!(region.backing, Backing::Anonymous { id: named, offset: 0 } if named == id)
                .then(|| region.range.start())
        })
    }

    /// Map `vmo`'s two pages shared below `end`, the first read-only and the
    /// second read and execute (a data page and the code beside it), and
    /// answer where.
    ///
    /// # Errors
    ///
    /// A VMO that is not two pages, no room below `end`, or no memory.
    pub fn map_shared_code(&self, vmo: Arc<Vmo>, end: u64) -> Result<u64, SpaceError> {
        self.map_shared_code_near(vmo, end.checked_sub(2 * PAGE_SIZE))
    }

    /// [`AddressSpace::map_shared_code`] at `hint` if the room is free there.
    fn map_shared_code_near(&self, vmo: Arc<Vmo>, hint: Option<u64>) -> Result<u64, SpaceError> {
        let len = 2 * PAGE_SIZE;
        if vmo.len_bytes() != len {
            return Err(SpaceError::BadRange);
        }
        let mut inner = self.inner.lock();
        let at = inner
            .map
            .find_free(len, PAGE_SIZE, hint)
            .ok_or(SpaceError::OutOfMemory)?;
        if !is_user_address(at) || at.checked_add(len).is_none_or(|end| end > USER_VIRT_END) {
            return Err(SpaceError::NotUserRange(at));
        }
        let data = PageRange::from_len(at, PAGE_SIZE).map_err(|_| SpaceError::BadRange)?;
        let code =
            PageRange::from_len(at + PAGE_SIZE, PAGE_SIZE).map_err(|_| SpaceError::BadRange)?;
        let shared = VmaFlags {
            shared: true,
            ..VmaFlags::READ
        };
        let id = inner.next_id;
        inner.next_id = inner.next_id.saturating_add(1);
        self.add_region(
            &mut inner,
            NewRegion {
                id,
                range: data,
                flags: shared,
                backing: Backing::Anonymous { id, offset: 0 },
                sharing: Sharing::Shared,
            },
            vmo,
        )?;
        let runnable = VmaFlags {
            execute: true,
            ..shared
        };
        let code_backing = Backing::Anonymous {
            id,
            offset: PAGE_SIZE,
        };
        // Counted in before the map takes it, as `add_region` counts.
        let counted = self.count_in(&inner, code, code_backing, runnable);
        let inserted = counted.and_then(|()| {
            inner
                .map
                .insert(code, runnable, code_backing) // FALLIBLE: refuses with `NoMemory`.
                .map_err(map_error)
        });
        if inserted.is_err() || fallible::insert(&mut inner.native, id, Ceiling::Kernel).is_err() {
            if counted.is_ok() {
                self.count_out(&inner, code, code_backing, runnable);
            }
            if inserted.is_ok() {
                let _ = inner.map.remove_quietly(code);
            }
            self.abandon_region(&mut inner, id, data);
            return Err(SpaceError::OutOfMemory);
        }
        Ok(at + PAGE_SIZE)
    }

    /// Give the space another view of the kernel's two-page code object that
    /// it maps at `at` (as [`AddressSpace::shared_code_at`] says): unmapped,
    /// and `vmo` mapped again at the same place. How a fork whose child is in
    /// another time namespace than its parent swaps the vDSO's data page for
    /// the one that makes every clock a system call, at the address its
    /// auxiliary vector already named (`docs/NAMESPACES.md` §12.1).
    ///
    /// # Errors
    ///
    /// As [`AddressSpace::map_shared_code`], and [`SpaceError::BadRange`] if
    /// the object did not land where the old one was, which is unmapped again
    /// then. The space is without the view on any error, and the caller must
    /// not run it.
    ///
    /// For a space no thread runs yet: a fork's child or a native process
    /// being loaded, both of which are abandoned on an error.
    pub fn replace_shared_code(&self, at: u64, vmo: Arc<Vmo>) -> Result<(), SpaceError> {
        let _layout = self.layout();
        self.unmap(at, 2 * PAGE_SIZE)?;
        let code = self.map_shared_code_near(vmo, Some(at))?;
        if code != at + PAGE_SIZE {
            let _ = self.unmap(code - PAGE_SIZE, 2 * PAGE_SIZE);
            return Err(SpaceError::BadRange);
        }
        Ok(())
    }

    /// The open file a file mapping's region names by `id`, for
    /// `/proc/<pid>/maps`.
    pub fn mapped_file(&self, id: u64) -> Option<Arc<dyn Any + Send + Sync>> {
        self.inner
            .lock()
            .files
            .get(&id)
            .map(|mapping| Arc::clone(&mapping.file))
    }
}

/// linuxd's own: what a fault brings with it (`BUILD-FLAGS.md`, `fault_ahead`). Shape-specific,
/// and in no kernel's image.
#[cfg(ferrix_load_built = "lift")]
impl AddressSpace {
    /// Map for reading, in this space's tables alone, the pages of a file mapping in the
    /// aligned group around `address` that the file's object already holds, and answer
    /// them: linuxd's fault-around, which places them with the fault's own page. A
    /// fault costs a program several times what it costs in the hybrid, and a warm
    /// `rustc` takes 20,000 of them, most reading files (`docs/microkernel/PERFORMANCE.md`).
    /// No page is read from a disk here, nothing is written, and a neighbour's trouble is
    /// no one's: it just stays out. Under the lock each look, and the walk with it: the
    /// shim frees an unlinked table at once (ledger 6537, A1).
    pub(crate) fn fault_around(&self, address: u64) -> ([u64; AROUND_PAGES as usize], usize) {
        let mut found = [0_u64; AROUND_PAGES as usize];
        let mut count = 0;
        let root = self.root * PAGE_SIZE;
        let page = address & !(PAGE_SIZE - 1);
        let group = page & !(AROUND_PAGES * PAGE_SIZE - 1);
        let reading = Access {
            write: false,
            execute: false,
        };
        for at in (0..AROUND_PAGES).map(|index| group + index * PAGE_SIZE) {
            if at == page {
                continue;
            }
            let resident = {
                let inner = self.inner.lock();
                master_translate!(self, root, at).is_none()
                    && inner.map.find(at).is_some_and(|region| {
                        let Backing::File { id, offset } = region.backing else {
                            return false;
                        };
                        let index = offset.saturating_add(at.saturating_sub(region.range.start()))
                            / PAGE_SIZE;
                        // Whether it is held is all this asks: `resolve` holds a neighbour
                        // to the region's rights, the file's end and a private copy as it
                        // holds the fault (the controls that dropped each here did not
                        // fire, ledger 6537).
                        inner
                            .objects
                            .get(&id)
                            .is_some_and(|file| file.page(index).is_some())
                    })
            };
            // As `write_ahead`: tables may be needed, and a refusal would count.
            let room = crate::object::quota::at_limit(
                crate::object::quota::charge_target(),
                crate::object::quota::Resource::Memory,
                4 * PAGE_SIZE,
            )
            .is_none();
            if resident && room && self.resolve(at, reading).is_ok() {
                found[count] = at;
                count += 1;
            }
        }
        (found, count)
    }

    /// A write fault on plain private anonymous memory whose page before is in already: a
    /// program walking up through fresh memory, whose next pages will fault one by one.
    /// Commit those up to [`AHEAD_PAGES`] with this one, in the same region, and answer them
    /// for linuxd's batch. A neighbour's trouble, a limit above all, is no one's: it stays
    /// out, and its own fault says.
    pub(crate) fn write_ahead(&self, address: u64) -> ([u64; AROUND_PAGES as usize], usize) {
        let mut found = [0_u64; AROUND_PAGES as usize];
        let mut count = 0;
        let root = self.root * PAGE_SIZE;
        let page = address & !(PAGE_SIZE - 1);
        let writing = Access {
            write: true,
            execute: false,
        };
        // How far this region goes, if it is plain and the walk has a page behind it.
        let end = {
            let inner = self.inner.lock();
            let plain = |region: &ferrix_vma::Vma| {
                let Backing::Anonymous { id, .. } = region.backing else {
                    return false;
                };
                permits(region.flags, writing)
                    && !region.flags.shared
                    && !region.flags.execute
                    && inner
                        .objects
                        .get(&id)
                        .is_some_and(|vmo| !vmo.is_pager_backed())
            };
            let behind = page
                .checked_sub(PAGE_SIZE)
                .is_some_and(|before| master_translate!(self, root, before).is_some());
            match inner.map.find(page) {
                Some(region) if behind && plain(region) => region.range.end(),
                _ => return (found, 0),
            }
        };
        for at in (1..=AHEAD_PAGES).map(|index| page + index * PAGE_SIZE) {
            let free = {
                let _inner = self.inner.lock();
                at < end && master_translate!(self, root, at).is_none()
            };
            // Looked at first: a charge refused here would be counted and audited against
            // a program that asked for nothing (ledger 6537, A6). A page and its tables.
            let room = crate::object::quota::at_limit(
                crate::object::quota::charge_target(),
                crate::object::quota::Resource::Memory,
                4 * PAGE_SIZE,
            )
            .is_none();
            if !free || !room || self.resolve(at, writing).is_err() {
                break;
            }
            found[count] = at;
            count += 1;
        }
        (found, count)
    }
}
