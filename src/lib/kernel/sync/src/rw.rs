//! The reader-writer lock, which only a kernel with the Linux personality takes.

use super::*;

/// The top bit of the state word, set while a writer holds the lock.
///
/// It is the top bit so that the reader count can use every other bit and still
/// be a plain increment.
pub(super) const RW_WRITER: usize = 1 << (usize::BITS - 1);

/// The bits of the state word holding the number of readers inside the lock.
pub(super) const RW_READERS: usize = !RW_WRITER;

/// A lock allowing many readers or one writer, preferring the writer.
///
/// For the tables the kernel reads constantly and writes almost never — the
/// mount table, the interrupt vector table, the module list — a mutual
/// exclusion lock would serialise every lookup against every other CPU's
/// lookup for no reason. This lets them all in at once and only excludes them
/// while something is being changed.
///
/// # Why writer-preferring
///
/// Once a writer is waiting, new readers are turned away and queue behind it,
/// so the writer gets in as soon as the readers already inside have left. A
/// reader-preferring lock has no such bound: on a table read by every CPU on
/// every syscall, a continuous stream of overlapping readers means the count
/// never reaches zero and the writer waits forever. The cost is the mirror
/// image — a stream of writers delays readers — which is the right trade for
/// data that is written rarely by construction.
///
/// # Not reentrant, in either direction
///
/// Taking a second read lock while holding one deadlocks if a writer arrived in
/// between: the outer reader waits for the inner one, which waits for the
/// writer, which waits for the outer one.
///
/// ```
/// # use ferrix_sync::RwSpinLock;
/// let table = RwSpinLock::new(0_u32);
/// {
///     let first = table.read();
///     let second = table.read();
///     assert_eq!(*first + *second, 0, "both readers are inside at once");
/// }
/// *table.write() = 5;
/// assert_eq!(*table.read(), 5, "the writer's change is visible to readers");
/// ```
pub struct RwSpinLock<T: ?Sized> {
    /// The writer bit and the reader count, in one word so that a reader
    /// entering and a writer entering contend for a single atomic.
    state: AtomicUsize,
    /// How many writers are waiting to get in.
    ///
    /// Separate from `state` because readers only need to look at it, never to
    /// change it, and a writer registering here must not disturb the reader
    /// count it is waiting to see drain.
    writers_waiting: AtomicUsize,
    /// The protected data, reachable only through a guard.
    data: UnsafeCell<T>,
}

// SAFETY: sending the lock sends the data it owns, which is what `T: Send`
// permits.
unsafe impl<T: ?Sized + Send> Send for RwSpinLock<T> {}

// SAFETY: `T: Send` because a writer's `&mut T` moves between threads, and
// `T: Sync` — unlike [`SpinLock`] — because read guards hand `&T` to several
// threads simultaneously, which is exactly what `Sync` licenses.
unsafe impl<T: ?Sized + Send + Sync> Sync for RwSpinLock<T> {}

impl<T> RwSpinLock<T> {
    /// Creates a lock in the unlocked state.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicUsize::new(0),
            writers_waiting: AtomicUsize::new(0),
            data: UnsafeCell::new(value),
        }
    }

    /// Consumes the lock and returns the protected value.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.data.into_inner()
    }
}

impl<T: ?Sized> RwSpinLock<T> {
    /// Takes a read lock, waiting for any writer that holds or is waiting.
    #[must_use = "the lock is released as soon as the guard is dropped"]
    pub fn read(&self) -> RwSpinLockReadGuard<'_, T> {
        loop {
            if self.try_enter_read() {
                return RwSpinLockReadGuard {
                    lock: self,
                    not_send: PhantomData,
                };
            }
            spin_loop();
        }
    }

    /// Takes a read lock if one is free right now.
    ///
    /// Fails while a writer holds the lock and also while one is merely
    /// waiting, because letting this reader in would be the reader preference
    /// the type does not have.
    #[must_use = "the lock is released as soon as the guard is dropped"]
    pub fn try_read(&self) -> Option<RwSpinLockReadGuard<'_, T>> {
        self.try_enter_read().then(|| RwSpinLockReadGuard {
            lock: self,
            not_send: PhantomData,
        })
    }

    /// One attempt to join the readers inside the lock.
    fn try_enter_read(&self) -> bool {
        // Relaxed: this is the writer-preference check, and it is advisory. A
        // writer that registers just after this load simply catches the next
        // reader instead of this one, which costs it one extra turn and no
        // correctness.
        if self.writers_waiting.load(Ordering::Relaxed) != 0 {
            return false;
        }
        // Relaxed: the state read here is only a proposal for the exchange
        // below, which is what carries the ordering.
        let state = self.state.load(Ordering::Relaxed);
        // A writer inside means no reader may enter; a saturated reader count
        // means the next increment would overflow into the writer bit and
        // silently hand this reader a writer's exclusion.
        if state & RW_WRITER != 0 || state & RW_READERS == RW_READERS {
            return false;
        }
        // Acquire on success: this is the operation that lets this CPU read the
        // data, so it pairs with the release of the writer that left. Relaxed
        // on failure, which reads nothing.
        self.state
            .compare_exchange(state, state + 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }
}

impl<T: ?Sized> RwSpinLock<T> {
    /// Takes the write lock, waiting for every reader and writer inside to
    /// leave, and turning away readers that arrive meanwhile.
    #[must_use = "the lock is released as soon as the guard is dropped"]
    pub fn write(&self) -> RwSpinLockWriteGuard<'_, T> {
        // Relaxed: this counter is a hint to readers, not a handoff of data.
        // What it has to be is visible soon, and any atomic increment is.
        let _waiting = self.writers_waiting.fetch_add(1, Ordering::Relaxed);
        while !self.try_enter_write() {
            spin_loop();
        }
        // Deregister only after the lock is held: while this writer waits, the
        // count is what keeps new readers out, and while it holds the lock the
        // writer bit does that job instead.
        let _waited = self.writers_waiting.fetch_sub(1, Ordering::Relaxed);
        RwSpinLockWriteGuard {
            lock: self,
            not_send: PhantomData,
        }
    }

    /// Takes the write lock if the lock is completely free right now.
    ///
    /// This does not register as a waiting writer: a caller that is willing to
    /// give up should not leave readers queueing behind a writer that has gone.
    #[must_use = "the lock is released as soon as the guard is dropped"]
    pub fn try_write(&self) -> Option<RwSpinLockWriteGuard<'_, T>> {
        self.try_enter_write().then(|| RwSpinLockWriteGuard {
            lock: self,
            not_send: PhantomData,
        })
    }

    /// One attempt to claim the lock exclusively.
    fn try_enter_write(&self) -> bool {
        // Only a state of exactly zero — no writer, no readers — may be
        // claimed. Acquire on success: this is the operation after which the
        // writer reads and modifies the data, so it pairs with the release of
        // every reader and writer that has left. Relaxed on failure.
        self.state
            .compare_exchange(0, RW_WRITER, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    /// Reports whether a writer held the lock at some instant during the call.
    #[must_use]
    pub fn is_write_locked(&self) -> bool {
        // Relaxed: a diagnostic, stale the moment it is returned.
        self.state.load(Ordering::Relaxed) & RW_WRITER != 0
    }

    /// Returns how many readers were inside the lock at some instant during
    /// the call, which is zero while a writer holds it.
    #[must_use]
    pub fn reader_count(&self) -> usize {
        // Relaxed, for the same reason as `is_write_locked`.
        let state = self.state.load(Ordering::Relaxed);
        if state & RW_WRITER != 0 {
            0
        } else {
            state & RW_READERS
        }
    }

    /// Borrows the protected data directly.
    ///
    /// `&mut self` proves no reader and no writer can be inside.
    pub fn get_mut(&mut self) -> &mut T {
        self.data.get_mut()
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwSpinLock<T> {
    /// Formats the lock without waiting, for the reason given on
    /// [`SpinLock`]'s `Debug`.
    ///
    /// It takes a *read* lock, which succeeds even while other readers are
    /// inside, so formatting a shared table does not have to wait for them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_read() {
            Some(guard) => f
                .debug_struct("RwSpinLock")
                .field("data", &&*guard)
                .finish(),
            None => f.write_str("RwSpinLock { data: <locked> }"),
        }
    }
}

impl<T: Default> Default for RwSpinLock<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// Proof that its holder is one of the readers inside an [`RwSpinLock`].
pub struct RwSpinLockReadGuard<'a, T: ?Sized> {
    /// The lock to leave on drop, and the data to hand out until then.
    lock: &'a RwSpinLock<T>,
    /// Makes the guard `!Send`, for the reason given on [`SpinLockGuard`].
    not_send: PhantomData<*const ()>,
}

// SAFETY: sharing a read guard shares `&T`, which is what `T: Sync` allows.
unsafe impl<T: ?Sized + Sync> Sync for RwSpinLockReadGuard<'_, T> {}

impl<T: ?Sized> Deref for RwSpinLockReadGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this guard exists only while its thread is counted among the
        // readers, and the writer bit cannot be set while the count is
        // non-zero, so no `&mut T` to the data can exist.
        unsafe { &*self.lock.data.get() }
    }
}

impl<T: ?Sized> Drop for RwSpinLockReadGuard<'_, T> {
    fn drop(&mut self) {
        // Release: a reader publishes nothing, but a writer waiting for the
        // count to reach zero acquires on the exchange that sees it, and that
        // pairing is what orders this reader's reads before the writer's
        // modifications.
        let _remaining = self.lock.state.fetch_sub(1, Ordering::Release);
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwSpinLockReadGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for RwSpinLockReadGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

/// Proof that its holder is the one writer inside an [`RwSpinLock`].
pub struct RwSpinLockWriteGuard<'a, T: ?Sized> {
    /// The lock to release on drop, and the data to hand out until then.
    lock: &'a RwSpinLock<T>,
    /// Makes the guard `!Send`, for the reason given on [`SpinLockGuard`].
    not_send: PhantomData<*const ()>,
}

// SAFETY: a shared reference to a write guard reaches the data only through
// `Deref`, so sharing one across threads shares `&T`, which `T: Sync` allows.
unsafe impl<T: ?Sized + Sync> Sync for RwSpinLockWriteGuard<'_, T> {}

impl<T: ?Sized> Deref for RwSpinLockWriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this guard exists only while its thread owns the writer bit,
        // and no reader can be counted while that bit is set, so no other
        // reference to the data exists.
        unsafe { &*self.lock.data.get() }
    }
}

impl<T: ?Sized> DerefMut for RwSpinLockWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, with `&mut self` additionally proving this is
        // the only borrow taken through the guard itself.
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<T: ?Sized> Drop for RwSpinLockWriteGuard<'_, T> {
    fn drop(&mut self) {
        // A plain store rather than clearing the bit: no reader can have joined
        // while the writer bit was set, so the whole word is known to be
        // exactly `RW_WRITER` and zero is the correct successor.
        //
        // Release: everything this writer changed has to be visible to the next
        // reader or writer, each of which acquires on the exchange that sees
        // this zero.
        self.lock.state.store(0, Ordering::Release);
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwSpinLockWriteGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for RwSpinLockWriteGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}
