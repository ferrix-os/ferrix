//! Refusals of linuxd's own native calls, asked from linuxd's normal mode, the only
//! mode they answer in (`docs/microkernel/M5-LIFT.md` §10, ledger 5714 (15)).
//! `test-linuxd` reads its line. What a program in restricted mode
//! is refused is the row `restricted-check`'s table gives each of them.

use ferrix_native::call::Syscall as _;
use ferrix_native::error::Error;
use ferrix_native::lift_calls;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::lift::{CLOCK_COUNTER_HZ, KIND_VMO};
use ferrix_native_abi::rights::{Requested, Rights};
use ferrix_rt::Kernel;

/// A number no table holds.
const NOBODY: Handle = Handle(0x7fff_fff0);

fn expect<T: core::fmt::Debug>(
    what: &'static str,
    got: Result<T, Error>,
    want: Error,
) -> Result<(), &'static str> {
    match got {
        Err(error) if error == want => Ok(()),
        other => {
            crate::println!("  lift-calls {what}: {other:?}, not {want:?}");
            Err(what)
        }
    }
}

/// Each refusal, on `job`, a handle of the wrong kind for every call here, and
/// `arena`, the writable arena's. The number that held, or the first that did not.
///
/// `log` and `console` are linuxd's handles to both, `console` zero for none.
pub fn run(
    job: Handle,
    (arena, executable): (Handle, Handle),
    (log, console): (Handle, Handle),
) -> Result<u32, &'static str> {
    let mask = [0_u8; ferrix_sched::WORDS * 8];
    let wrong_words = [0_u8; (ferrix_sched::WORDS + 1) * 8];
    expect(
        "DEBUG_WRITE, no such handle",
        lift_calls::debug_write(Kernel, NOBODY, b"x"),
        Error::BadHandle,
    )?;
    expect(
        "DEBUG_WRITE, a job",
        lift_calls::debug_write(Kernel, job, b"x"),
        Error::WrongType,
    )?;
    expect(
        "OBJECT_KIND, no such handle",
        lift_calls::object_kind(Kernel, NOBODY),
        Error::BadHandle,
    )?;
    expect(
        "CLOCK_READ, no such clock",
        lift_calls::clock_read(Kernel, 99),
        Error::InvalidArgs,
    )?;
    expect(
        "THREAD_AFFINITY, a job",
        lift_calls::thread_affinity(Kernel, job.0, &mask),
        Error::WrongType,
    )?;
    expect(
        "THREAD_AFFINITY, too many words",
        lift_calls::thread_affinity(Kernel, 0, &wrong_words),
        Error::InvalidArgs,
    )?;
    expect(
        "THREAD_AFFINITY, no processor",
        lift_calls::thread_affinity(Kernel, 0, &mask),
        Error::InvalidArgs,
    )?;
    expect(
        "BOOTSTRAP_MOVE, a job for a process",
        lift_calls::bootstrap_move(Kernel, job, NOBODY, false),
        Error::WrongType,
    )?;
    // The arena: a VMO, which can be neither copied nor handed on (ledger 6012, R5).
    let (kind, rights) =
        lift_calls::object_kind(Kernel, arena).map_err(|_| "OBJECT_KIND, the arena")?;
    if kind != KIND_VMO || rights & (Rights::DUPLICATE.0 | Rights::TRANSFER.0) != 0 {
        crate::println!("  lift-calls the arena: kind {kind}, rights {rights:#x}");
        return Err("the arena keeps a right to be copied or moved");
    }
    let arena_view =
        core::mem::ManuallyDrop::new(ferrix_native::handle::OwnedHandle::from_raw(Kernel, arena));
    expect(
        "the arena's duplicate",
        arena_view.duplicate(Requested::Same).map(|copy| copy.raw()),
        Error::AccessDenied,
    )?;
    expect(
        "the arena to a private table",
        ferrix_native::region::handle_to_private(Kernel, arena, Requested::Same),
        Error::AccessDenied,
    )?;
    own_alone(log, Rights::WRITE, "the log's handle")?;
    if console.0 != 0 {
        own_alone(console, Rights::READ, "the console's handle")?;
    }
    // Asked of a kernel whose clock is the counter: a frequency, and it ticks.
    let _ = lift_calls::clock_read(Kernel, CLOCK_COUNTER_HZ)
        .map_err(|_| "CLOCK_READ, the frequency")?;
    // L.object.315: the three questions EL0 cannot answer itself, and any other refused.
    let hwcaps = lift_calls::clock_read(Kernel, ferrix_native_abi::lift::CLOCK_HWCAP)
        .map_err(|_| "CLOCK_READ, the hwcaps")?;
    // Every AArch64 core has fp and asimd; x86-64's answer is the kernel's own, unasked here.
    if cfg!(not(target_arch = "x86_64")) && hwcaps == 0 {
        return Err("CLOCK_READ answered no hwcaps");
    }
    let _ = lift_calls::clock_read(Kernel, ferrix_native_abi::lift::CLOCK_HWCAP2)
        .map_err(|_| "CLOCK_READ, the second hwcaps")?;
    let processor = lift_calls::clock_read(Kernel, ferrix_native_abi::lift::CLOCK_CPU)
        .map_err(|_| "CLOCK_READ, the processor")?;
    if processor as usize >= crate::smp::count() {
        return Err("CLOCK_READ answered a processor past the last");
    }
    expect(
        "CLOCK_READ with an unknown question",
        lift_calls::clock_read(Kernel, 1_000),
        Error::InvalidArgs,
    )?;
    reserve(job, arena)?;
    window(job, arena, executable)?;
    give_back(job, arena, executable)?;
    devmgr_authority(job, arena)?;
    native_clone()?;
    crate::println!("  vm-max native clone isolation and lifetime ok");
    arch_prctl_answers_nosys()?;
    Ok(21)
}

/// linuxd's handle to what no Linux program may hold has `rights` and no more, whatever it
/// came with (L.object.324, `docs/microkernel/NINIT.md` N3): so none can be given one.
fn own_alone(handle: Handle, rights: Rights, what: &'static str) -> Result<(), &'static str> {
    let (_, held) = lift_calls::object_kind(Kernel, handle).map_err(|_| what)?;
    if held != rights.0 {
        crate::println!("  lift-calls {what}: rights {held:#x}, and it is linuxd's alone");
        return Err("linuxd keeps a right to hand on its log or its console");
    }
    Ok(())
}

/// A detached manager has no starter in linuxd. Keep the two distinct
/// refusals even if the kernel no longer builds the pid 1 restart path.
fn devmgr_authority(job: Handle, arena: Handle) -> Result<(), &'static str> {
    use core::mem::ManuallyDrop;
    use ferrix_native::handle::OwnedHandle;
    use ferrix_native::job::Job;
    // The bootstrap handles remain owned by linuxd.
    let target = ManuallyDrop::new(Job::from_owned(OwnedHandle::from_raw(Kernel, job)));
    for (handle, error) in [(NOBODY, Error::BadHandle), (arena, Error::WrongType)] {
        let starter = ManuallyDrop::new(OwnedHandle::from_raw(Kernel, handle));
        if ferrix_native::pending::start_devmgr(&starter, &target).err() != Some(error) {
            return Err("DEVMGR_START without a starter");
        }
    }
    crate::println!("  devmgr   missing and wrong-type starters refused");
    Ok(())
}

/// Ordinary native spaces retain their clone contract even when Linux
/// programs use placed windows. Exercise both directions of private COW.
fn native_clone() -> Result<(), &'static str> {
    use ferrix_native::space::{self, Access};
    const PAGE: usize = 4096;
    let parent = space::create(Kernel).map_err(|_| "clone source")?;
    let at = parent
        .allocate(None, 3 * PAGE, Access::ReadWrite)
        .map_err(|_| "clone allocate")?;
    for (offset, byte) in [(0, 11), (PAGE, 22), (2 * PAGE, 33)] {
        if parent.write(at + offset, &[byte]) != Ok(1) {
            return Err("clone seed");
        }
    }
    let last = at + 2 * PAGE;
    parent
        .protect(last, PAGE, Access::Read)
        .map_err(|_| "clone protect")?;
    let child = parent.clone_space().map_err(|_| "SPACE_CLONE")?;
    if child.write(at, &[44]) != Ok(1) || parent.write(at + PAGE, &[55]) != Ok(1) {
        return Err("clone private write");
    }
    if child.write(last, &[66]) != Err(Error::Fault) {
        return Err("clone lost read-only protection");
    }
    let mut byte = [0];
    for (offset, expected) in [(0, 11), (PAGE, 55), (2 * PAGE, 33)] {
        if parent.read(at + offset, &mut byte) != Ok(1) || byte != [expected] {
            return Err("clone changed source");
        }
    }
    parent.unmap(at, PAGE).map_err(|_| "clone source unmap")?;
    drop(parent);
    for (offset, expected) in [(0, 44), (PAGE, 22), (2 * PAGE, 33)] {
        if child.read(at + offset, &mut byte) != Ok(1) || byte != [expected] {
            return Err("clone lost contents after source close");
        }
    }
    Ok(())
}

/// `arch_prctl`'s number from normal mode answers `ENOSYS`: a user kernel has no writer of
/// a thread's own `FS` record for K1's fast path to find moved (ledger 6464 Z2, 6981).
fn arch_prctl_answers_nosys() -> Result<(), &'static str> {
    #[cfg(target_arch = "x86_64")]
    {
        const ARCH_PRCTL: usize = 158;
        const ARCH_SET_FS: usize = 0x1002;
        // SAFETY: a call that writes no memory of this program's, whatever it answers.
        let answer =
            unsafe { ferrix_rt::linux::call(ARCH_PRCTL, [ARCH_SET_FS, 0x1000, 0, 0, 0, 0]) };
        if answer != Err(ferrix_linux_abi::errno::Errno::ENOSYS) {
            crate::println!("  lift-calls arch_prctl from normal mode: {answer:?}, not ENOSYS");
            return Err("arch_prctl from normal mode");
        }
    }
    Ok(())
}

/// `THREAD_RESERVE`'s authority (ledger 7088 E.2): a job handle with `SET_LIMIT`, at or above
/// the caller's own job; in a kernel without `schedule=edf`, no such call.
///
/// Verifies: L.sched.182
fn reserve(job: Handle, arena: Handle) -> Result<(), &'static str> {
    let asked =
        |handle| lift_calls::thread_reserve(Kernel, handle, 1_000_000, 10_000_000, 10_000_000);
    if cfg!(not(ferrix_schedule = "edf")) {
        return expect("THREAD_RESERVE, no edf", asked(job), Error::Unsupported);
    }
    expect("THREAD_RESERVE on a VMO", asked(arena), Error::WrongType)?;
    let child = ferrix_native::job::Job::from_owned(ferrix_native::handle::OwnedHandle::from_raw(
        Kernel, job,
    ));
    let held = core::mem::ManuallyDrop::new(child);
    let below = held
        .create_child()
        .map_err(|_| "no child job for THREAD_RESERVE's case")?
        .into_owned();
    expect(
        "THREAD_RESERVE on a job beneath the caller's",
        asked(below.raw()),
        Error::AccessDenied,
    )?;
    let weak = held
        .duplicate(Requested::Exactly(ferrix_native_abi::rights::Rights::WAIT))
        .map_err(|_| "no duplicate for THREAD_RESERVE's case")?
        .into_owned();
    expect(
        "THREAD_RESERVE without SET_LIMIT",
        asked(weak.raw()),
        Error::AccessDenied,
    )
}

/// `SPACE_WINDOW` and `SPACE_PLACE`'s refusals (ledger 6411, W5, W6), on a process
/// made for the purpose and never started.
fn window(job: Handle, arena: Handle, executable: Handle) -> Result<(), &'static str> {
    use ferrix_native_abi::lift::{PLACE_EXECUTE, PLACE_MOST, PLACE_WRITE};
    let (process, space) =
        crate::sys::process_new(b"lift-check").map_err(|()| "a process for the window's check")?;
    // Never launched, so no last thread will close either handle.
    let _process = ferrix_native::handle::OwnedHandle::from_raw(Kernel, Handle(process));
    let space = Handle(space.raw());
    let view = ferrix_native::space::Space::from_owned(
        ferrix_native::handle::OwnedHandle::from_raw(Kernel, space),
    );
    let page: u64 = 0x10_0000;
    let entry = |flags: u64, offset: u64| {
        let mut bytes = [0_u8; 16];
        bytes[..8].copy_from_slice(&(page | flags).to_le_bytes());
        bytes[8..].copy_from_slice(&offset.to_le_bytes());
        bytes
    };
    expect(
        "SPACE_WINDOW, a job",
        lift_calls::space_window(Kernel, job),
        Error::WrongType,
    )?;
    expect(
        "SPACE_PLACE, written and run",
        lift_calls::space_place(
            Kernel,
            space,
            executable,
            &entry(PLACE_WRITE | PLACE_EXECUTE, 0),
        ),
        Error::AccessDenied,
    )?;
    expect(
        "SPACE_PLACE, run through a handle that may not",
        lift_calls::space_place(Kernel, space, arena, &entry(PLACE_EXECUTE, 0)),
        Error::AccessDenied,
    )?;
    expect(
        "SPACE_PLACE, past the object",
        lift_calls::space_place(Kernel, space, arena, &entry(0, 1 << 40)),
        Error::InvalidArgs,
    )?;
    let many = [0_u8; (PLACE_MOST + 1) * 16];
    expect(
        "SPACE_PLACE, too many",
        lift_calls::space_place(Kernel, space, arena, &many),
        Error::InvalidArgs,
    )?;
    if !matches!(view.clone_space(), Err(Error::Unsupported)) {
        return Err("SPACE_CLONE on a window");
    }
    let writable = core::mem::ManuallyDrop::new(ferrix_native::vmo::Vmo::from_owned(
        ferrix_native::handle::OwnedHandle::from_raw(Kernel, arena),
    ));
    expect(
        "SPACE_MAP on a window",
        view.map(
            &writable,
            Some(page as usize),
            4096,
            ferrix_native::space::Access::Read,
            0,
        ),
        Error::BadState,
    )?;
    Ok(())
}

/// `VMO_GIVE_BACK`'s refusals, and what another processor reads of a page that went and
/// came again (`docs/microkernel/M5-LIFT.md` §13): never the frame it had.
///
/// Verifies: L.object.433
fn give_back(job: Handle, arena: Handle, executable: Handle) -> Result<(), &'static str> {
    if cfg!(ferrix_kernel_memory = "retyped") {
        return expect(
            "VMO_GIVE_BACK under a promise",
            lift_calls::vmo_give_back(Kernel, arena, 0, 1),
            Error::Unsupported,
        );
    }
    expect(
        "VMO_GIVE_BACK, a job",
        lift_calls::vmo_give_back(Kernel, job, 0, 1),
        Error::WrongType,
    )?;
    expect(
        "VMO_GIVE_BACK, a handle that may not write",
        lift_calls::vmo_give_back(Kernel, executable, 0, 1),
        Error::AccessDenied,
    )?;
    expect(
        "VMO_GIVE_BACK, past the object",
        lift_calls::vmo_give_back(Kernel, arena, 1 << 40, 1),
        Error::BadState,
    )?;
    expect(
        "VMO_GIVE_BACK, a second record",
        lift_calls::vmo_give_back(Kernel, arena, 0, 0),
        Error::BadState,
    )?;
    if !lift_calls::clock_read(Kernel, ferrix_native_abi::lift::CLOCK_SPARE_FRAMES)
        .is_ok_and(|spare| spare != 0)
    {
        return Err("CLOCK_READ says the kernel has nothing left as linuxd starts");
    }
    crate::println!("  lift-calls VMO_GIVE_BACK's 4 refusals held");
    stale::run()
}

/// A reader on another processor, and a page given back under it.
mod stale {
    use core::sync::atomic::{AtomicU64, Ordering};

    /// The page's address, and 0 to end the reader.
    static PAGE: AtomicU64 = AtomicU64::new(0);
    /// What the reader last read, plus one; how often it read; and the processor it is on.
    static READ: AtomicU64 = AtomicU64::new(0);
    static READS: AtomicU64 = AtomicU64::new(0);
    static ON: AtomicU64 = AtomicU64::new(u64::MAX);
    /// Rounds judged at most, and those tried for them.
    const ROUNDS: u64 = 1024;
    const TRIES: u64 = 4096;

    fn reader(_: usize) {
        loop {
            let page = PAGE.load(Ordering::SeqCst);
            if page == 0 {
                return;
            }
            // SAFETY: a frame `run` holds until this has ended.
            let word = unsafe { core::ptr::read_volatile(page as *const u64) };
            ON.store(
                crate::smp::this_cpu().map_or(0, |cpu| cpu.logical) as u64,
                Ordering::SeqCst,
            );
            READ.store(word, Ordering::SeqCst);
            let _ = READS.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Wait for two whole reads begun after now, `false` when the reader does not run.
    fn read_again() -> bool {
        let from = READS.load(Ordering::SeqCst);
        let until = crate::timer::now_nanos().saturating_add(1_000_000_000);
        while READS.load(Ordering::SeqCst) < from + 2 {
            if crate::timer::now_nanos() > until {
                return false;
            }
            crate::sched::sleep_for(1_000);
        }
        true
    }

    pub(super) fn run() -> Result<(), &'static str> {
        let frame = crate::mm::allocate_frames(0).ok_or("no frame for VMO_GIVE_BACK's case")?;
        let page = crate::mm::direct_map(frame * 4096);
        // SAFETY: the frame just taken, which only this and the reader know.
        let write = |word: u64| unsafe { core::ptr::write_volatile(page as *mut u64, word) };
        write(1);
        PAGE.store(page, Ordering::SeqCst);
        let task = crate::sched::spawn("stale-read", reader, 0, 0)?;
        let mut judged = 0;
        let mut outcome = Ok(());
        for round in 1..=TRIES {
            if judged == ROUNDS || outcome.is_err() || (judged == 0 && round > 64) {
                break;
            }
            // The reader has the page's translation, on a processor that is not this one.
            write(round);
            if !read_again() {
                break;
            }
            let there = ON.load(Ordering::SeqCst);
            match crate::sys::arena::give_back(frame, 1) {
                Ok((1, 0)) => {}
                Ok(_) => outcome = Err("a frame nothing placed or holds was not given back"),
                Err(_) => outcome = Err("VMO_GIVE_BACK was refused for a frame of the arena"),
            }
            // A fresh page now, or the old frame for whoever still reaches it.
            let fresh = round + (1 << 32);
            write(fresh);
            core::sync::atomic::fence(Ordering::SeqCst);
            if !read_again() {
                break;
            }
            let got = READ.load(Ordering::SeqCst);
            if got != fresh {
                let again = read_again();
                crate::println!(
                    "  lift-calls round {round}: read {got:#x}, not {fresh:#x}, on processor {} from {}; \
                     then {again} {:#x}",
                    ON.load(Ordering::SeqCst),
                    crate::smp::this_cpu().map_or(0, |cpu| cpu.logical),
                    READ.load(Ordering::SeqCst),
                );
                outcome = Err("a processor read the frame a page had given back");
            }
            let here = crate::smp::this_cpu().map_or(0, |cpu| cpu.logical) as u64;
            judged += u64::from(there != here && there == ON.load(Ordering::SeqCst));
        }
        PAGE.store(0, Ordering::SeqCst);
        crate::sched::wait_until_gone(&task, 10_000_000_000)?;
        crate::mm::deallocate_frames(frame, 0);
        outcome?;
        if judged == 0 {
            crate::println!("  lift-calls a page given back, read elsewhere: NOT JUDGED");
        } else {
            crate::println!("  lift-calls a page given back, read elsewhere: {judged} rounds held");
        }
        Ok(())
    }
}
