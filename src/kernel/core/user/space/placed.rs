//! Ring 0 installs checked leaves. The owner of a window keeps the VMOs
//! until `AddressSpace::drop` has torn down its tables.
use super::*;

/// The most objects one window's pages may come from.
const PLACED_OBJECTS: usize = 4096;

#[derive(Debug)]
pub(super) struct Window {
    open: AtomicBool,
    held: SpinLock<Vec<Arc<Vmo>>>,
}

impl Window {
    pub(super) fn new() -> Self {
        Self {
            open: AtomicBool::new(false),
            held: SpinLock::new(Vec::new()),
        }
    }
}

impl AddressSpace {
    /// Whether its pages are placed, with no regions (ledger 6411).
    pub fn is_window(&self) -> bool {
        self.window.open.load(Ordering::Acquire)
    }

    /// Make this a window: a restricted space, not measured, with nothing in it (W6).
    pub fn open_window(&self) -> Result<(), SpaceError> {
        let inner = self.inner.lock();
        if !self.is_bound() || self.is_measured() || inner.map.iter().next().is_some() {
            return Err(SpaceError::Refused(0));
        }
        self.window.open.store(true, Ordering::Release);
        Ok(())
    }

    /// A copy's touch of a placed page: as the page table says, under the lock a place
    /// takes, so the frame cannot be changed under it.
    pub(super) fn with_placed<R>(
        &self,
        address: u64,
        access: Access,
        touch: impl FnOnce(u64) -> R,
    ) -> Result<Option<R>, SpaceError> {
        let _inner = self.inner.lock();
        let root = self.root * PAGE_SIZE;
        let Some(flags) = master_flags!(self, root, address) else {
            return Ok(None);
        };
        if access.write && !flags.write {
            return Ok(None);
        }
        let Some(physical) = master_translate!(self, root, address) else {
            return Ok(None);
        };
        let virt = mm::direct_map_ram(physical).ok_or(SpaceError::Refused(address))?;
        Ok(Some(touch(virt)))
    }

    /// Place `entries`, in order, stopping at the first refusal: how many went in, and
    /// the refusal. Each is a virtual page and a page of `vmo`, checked as a mapping by
    /// handle is, and what replaced or lost a right is shot down before this returns
    /// (W4, W5). A window has no region and no rmap: the object is held instead (W3).
    pub fn place(
        &self,
        vmo: &Arc<Vmo>,
        ceiling_write: bool,
        ceiling_execute: bool,
        entries: &[(u64, u64, bool, bool)],
    ) -> (usize, Option<SpaceError>) {
        if !self.is_window() {
            return (0, Some(SpaceError::Refused(0)));
        }
        if !vmo.mark_placed() {
            return (0, Some(SpaceError::Refused(0)));
        }
        {
            let mut held = self.window.held.lock();
            if !held.iter().any(|known| Arc::ptr_eq(known, vmo)) {
                if held.len() >= PLACED_OBJECTS {
                    return (0, Some(SpaceError::OutOfMemory));
                }
                if fallible::try_push(&mut held, Arc::clone(vmo)).is_err() {
                    return (0, Some(SpaceError::OutOfMemory));
                }
            }
        }
        let mut done = 0;
        let mut refusal = None;
        let mut pages = TlbPages::new();
        let root = self.root * PAGE_SIZE;
        let cpus = {
            let inner = self.inner.lock();
            for &(virt, offset, write, execute) in entries {
                let in_range = virt.is_multiple_of(PAGE_SIZE)
                    && offset.is_multiple_of(PAGE_SIZE)
                    && is_user_address(virt)
                    && virt
                        .checked_add(PAGE_SIZE)
                        .is_some_and(|end| end <= SHARED_BASE)
                    && offset
                        .checked_add(PAGE_SIZE)
                        .is_some_and(|end| end <= vmo.len_bytes());
                if !in_range {
                    refusal = Some(SpaceError::BadRange);
                    break;
                }
                if (write && (execute || !ceiling_write)) || (execute && !ceiling_execute) {
                    refusal = Some(SpaceError::Refused(virt));
                    break;
                }
                let Ok(frame) = vmo.commit_placed(offset / PAGE_SIZE) else {
                    refusal = Some(SpaceError::OutOfMemory);
                    break;
                };
                let present = master_translate!(self, root, virt).is_some();
                #[allow(clippy::excessive_nesting, reason = "one walk's page, in place")]
                if present {
                    let Ok(range) = PageRange::from_len(virt, PAGE_SIZE) else {
                        refusal = Some(SpaceError::BadRange);
                        break;
                    };
                    self.unmap_range(range, &mut pages);
                }
                let flags = typed(user_page(write, execute), vmo);
                if mm::map_in(root, virt, frame * PAGE_SIZE, PAGE_SIZE, flags).is_err() {
                    refusal = Some(SpaceError::OutOfMemory);
                    break;
                }
                done += 1;
            }
            self.begin_shootdown(&inner)
        };
        self.shoot(&cpus, &mut pages);
        (done, refusal)
    }

    /// A window's half of an unmap: its leaves in `range` down, what to flush, and who to
    /// tell if anyone. At the shootdown's return, no translation of the range is on any
    /// processor (W4): only what came down is named, and a shootdown still out from another
    /// call, which may be of a leaf this one found gone, asks for everything; a range with
    /// nothing in it and none out begins none, and `begun` stays (ledger 6421).
    pub(super) fn window_take_down(&self, range: PageRange) -> (TlbPages, Option<CpuSet>) {
        let inner = self.inner.lock();
        let mut pages = mm::unmap_placed(self.root * PAGE_SIZE, range.start(), range.bytes());
        if self.flushes.pending.load(Ordering::SeqCst) > 0 {
            pages.everything();
        }
        let cpus = (!pages.is_empty()).then(|| self.begin_shootdown(&inner));
        (pages, cpus)
    }
}
