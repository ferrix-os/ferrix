//! M5's calls (`docs/microkernel/M5-LIFT.md` §2), answered under
//! `personality=user`. The Linux-free appliance also has the two clocks
//! and bounded reads from the seeded kernel random generator.
//! Two take a handle only the kernel's start of linuxd gives: a restricted
//! program's native number reaches this dispatch, and without the handle it
//! reaches neither the log nor the keyboard.

use super::{Errno, NativeCall, Process};

#[cfg(not(ferrix_personality = "user"))]
pub(super) fn call(_call: NativeCall, _process: &Process, _a: &[u64; 6]) -> Result<usize, Errno> {
    #[cfg(ferrix_linux_abi = "off")]
    if matches!(_call, NativeCall::RandomFill) {
        use ferrix_native_abi::status;
        if !crate::random::ready_for_signing() {
            return Err(status::BAD_STATE);
        }
        let mut bytes = [0u8; 4096];
        let count = usize::try_from(_a[1]).map_err(|_| status::INVALID_ARGS)?;
        let out = bytes.get_mut(..count).ok_or(status::INVALID_ARGS)?;
        crate::random::fill(out);
        crate::syscall::uaccess::copy_to_user(_process.caller_space(), _a[0], out)
            .map_err(|_| status::FAULT)?;
        return Ok(0);
    }
    #[cfg(ferrix_linux_abi = "off")]
    if matches!(_call, NativeCall::ClockRead) {
        return match _a[0] {
            0 => Ok(crate::timer::now_nanos() as usize),
            1 => crate::timer::wall_seconds()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or(ferrix_native_abi::status::BAD_STATE),
            _ => Err(ferrix_native_abi::status::INVALID_ARGS),
        };
    }
    Err(Errno::ENOSYS)
}

#[cfg(ferrix_personality = "user")]
pub(super) use served::call;

#[cfg(ferrix_personality = "user")]
mod served {
    use ferrix_native_abi::handle::Handle;
    use ferrix_native_abi::rights::Rights;
    use ferrix_native_abi::types::LogLine;

    use super::{Errno, NativeCall, Process};
    use crate::console::log;
    use crate::object::Object;
    use crate::syscall::native::{copy_in, table_error};
    use crate::syscall::uaccess;
    use ferrix_native_abi::status;

    /// The most bytes one call moves: its time is bounded by this.
    const MOST: u64 = 4096;

    /// A line's text, as far as it is text: a holder's bytes go on the console.
    struct LogText<'a>(&'a [u8]);

    impl core::fmt::Display for LogText<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            let text = self.0.strip_suffix(b"\n").unwrap_or(self.0);
            let text = core::str::from_utf8(text).unwrap_or("(not text)");
            // One line whatever is in it: a second would be the kernel's, with no writer named.
            for (at, part) in text.split(['\n', '\r']).enumerate() {
                if at > 0 {
                    f.write_str(" ")?;
                }
                f.write_str(part)?;
            }
            Ok(())
        }
    }

    fn holds(process: &Process, handle: u64, wanted: &Object, right: Rights) -> Result<(), Errno> {
        let handle = Handle(u32::try_from(handle).map_err(|_| status::BAD_HANDLE)?);
        process.with_handles(|table| {
            let (object, rights) = table.get(handle).map_err(table_error)?;
            if core::mem::discriminant(object) != core::mem::discriminant(wanted) {
                return Err(status::WRONG_TYPE);
            }
            if !rights.contains(right) {
                return Err(status::ACCESS_DENIED);
            }
            Ok(())
        })
    }

    /// `DEBUG_WRITE`: a holder's bytes on the console, within its budget.
    fn debug_write(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
        holds(process, a[0], &Object::DebugLog, Rights::WRITE)?;
        if a[2] > MOST {
            return Err(status::INVALID_ARGS);
        }
        if !process.debug_budget_takes(a[2]) {
            return Err(status::SHOULD_WAIT);
        }
        let bytes = copy_in(process, a[1], a[2] as usize)?;
        // Who said a measured process's line is the kernel's to say: a QM
        // process's line can read as anything, and carries no such word.
        if process.own_space().is_measured() {
            crate::console::println!("  [{}] {}", process.pid(), LogText(&bytes));
        } else {
            crate::console::write_bytes(&bytes);
        }
        Ok(0)
    }

    /// `DEBUG_READ`: a line of the kernel log, whole or its start, with its number, its time
    /// and whose it is. A line overwritten while it was copied is passed over for the next,
    /// so many times and no more, however fast the log is written.
    ///
    /// Never inlined: its buffer would be on every native call's stack.
    #[inline(never)]
    fn debug_read(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
        const HEAD: usize = LogLine::BYTES;
        /// The head and the most of a line one call answers: a longer one is cut.
        const ROOM: usize = 2048;
        /// The most lines one call tries.
        const TRIES: usize = 8;
        holds(process, a[0], &Object::DebugLog, Rights::READ)?;
        let mut out = [0_u8; ROOM];
        let room = usize::try_from(a[3])
            .unwrap_or(ROOM)
            .min(ROOM)
            .checked_sub(HEAD)
            .ok_or(status::INVALID_ARGS)?;
        let mut seq = a[1];
        for _ in 0..TRIES {
            let line = log::line_from(seq).ok_or(status::SHOULD_WAIT)?;
            let length = usize::try_from(line.end.saturating_sub(line.start)).unwrap_or(room);
            let text = length.min(room);
            let mut cursor = line.start;
            let read = log::read(
                &mut cursor,
                out.get_mut(HEAD..HEAD + text).unwrap_or_default(),
            );
            if read.lost != 0 || read.copied != text {
                seq = line.seq.saturating_add(1);
                continue;
            }
            let head = LogLine {
                seq: line.seq,
                usec: line.usec,
                length: u32::try_from(length).unwrap_or(u32::MAX),
                priority: u32::from(line.priority),
            };
            for (to, byte) in out.iter_mut().zip(head.encode()) {
                *to = byte;
            }
            let said = out.get(..HEAD + text).unwrap_or_default();
            uaccess::copy_to_user(process.caller_space(), a[2], said).map_err(|_| status::FAULT)?;
            return Ok(said.len());
        }
        Err(status::SHOULD_WAIT)
    }

    /// The thread a `THREAD_AFFINITY` names, if its handle may manage it.
    fn managed_thread(
        object: &Object,
        rights: Rights,
    ) -> Result<alloc::sync::Arc<crate::object::bare::ThreadRef>, Errno> {
        let Object::Thread(thread) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(alloc::sync::Arc::clone(thread))
    }

    /// `THREAD_RESERVE`: the kernel's own authority, a job handle with `SET_LIMIT`, ahead of
    /// anything linuxd asks of a program (ledger 7088 E.2).
    #[cfg(ferrix_schedule = "edf")]
    fn thread_reserve(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
        use crate::sched::reserve::{self, Refusal, Reservation};
        let job = super::super::job_in(
            process,
            Handle(u32::try_from(a[0]).map_err(|_| status::BAD_HANDLE)?),
            Rights::SET_LIMIT,
        )?;
        let mut at = process.job();
        while !alloc::sync::Arc::ptr_eq(&at, &job) {
            let up = at.parent().cloned().ok_or(status::ACCESS_DENIED)?;
            at = up;
        }
        // On the job the handle names; the budget's words are in the kernel's own log of it.
        crate::audit::limit_set(
            crate::audit::LIMIT_SET,
            crate::audit::Subject::of(process),
            job.id(),
            ferrix_native_abi::nr::THREAD_RESERVE as u64,
            a[1],
        );
        let answer = if a[1] == 0 && a[2] == 0 && a[3] == 0 {
            reserve::give_back()
        } else {
            reserve::take(Reservation {
                runtime_ns: a[1],
                deadline_ns: a[2],
                period_ns: a[3],
            })
        };
        match answer {
            Ok(()) => Ok(0),
            Err(Refusal::Malformed) => Err(status::INVALID_ARGS),
            Err(Refusal::Unschedulable | Refusal::Full) => Err(status::LIMIT_REACHED),
            Err(Refusal::Already) => Err(status::BAD_STATE),
        }
    }

    /// Without `schedule=edf`, the call has no body.
    #[cfg(not(ferrix_schedule = "edf"))]
    fn thread_reserve(_: &Process, _: &[u64; 6]) -> Result<usize, Errno> {
        Err(status::NOT_SUPPORTED)
    }

    /// `CLOCK_READ`'s answers (`ferrix_native_abi::lift`): 0 the monotonic clock in
    /// nanoseconds, 1 the wall clock's whole seconds, untrusted (NATIVE-SERVICES.md §8,
    /// NS-11a; `BAD_STATE` while nothing set it, never 1970), 2 the counter's rate where
    /// ring 3 can read it, 3 and 4 the hwcaps, 5 the caller's processor; any other
    /// question `INVALID_ARGS`. 6 the frames free above what no program's page may take,
    /// to a process of a region alone, without `kernel_memory=retyped`.
    fn clock_read(process: &Process, question: u64) -> Result<usize, Errno> {
        match question {
            0 => Ok(crate::timer::now_nanos() as usize),
            1 => crate::timer::wall_seconds()
                .and_then(|seconds| usize::try_from(seconds).ok())
                .ok_or(status::BAD_STATE),
            // The counter's rate, to a lift that reads the counter itself.
            2 => Ok(if crate::arch::lift_reads_counter() {
                crate::timer::counter_hz() as usize
            } else {
                0
            }),
            3 => Ok(crate::arch::user_hwcaps().0 as usize),
            4 => Ok(crate::arch::user_hwcaps().1 as usize),
            5 => crate::smp::this_cpu()
                .map(|cpu| cpu.logical)
                .ok_or(status::BAD_STATE),
            #[cfg(not(ferrix_kernel_memory = "retyped"))]
            6 if process.region().is_some() => {
                Ok(crate::mm::free_frames().saturating_sub(crate::mm::program_floor()) as usize)
            }
            _ => Err(status::INVALID_ARGS),
        }
    }

    /// `VMO_GIVE_BACK`: only for a region's own memory, which linuxd's arena is, and only
    /// while no promise covers it: under `kernel_memory=retyped` its frames are its own.
    #[cfg(not(ferrix_kernel_memory = "retyped"))]
    fn vmo_give_back(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
        let region = process.region().ok_or(status::BAD_STATE)?;
        let mask = u32::try_from(a[2]).map_err(|_| status::INVALID_ARGS)?;
        let (vmo, _) =
            crate::syscall::native::lift_vmo(process, a[0], Rights::WRITE | Rights::MAP)?;
        if mask == 0 {
            return vmo.record_placed().then_some(0).ok_or(status::BAD_STATE);
        }
        vmo.give_back_unplaced(region.space(), a[1], mask)
            .map(|(absent, placed)| (u64::from(placed) << 32 | u64::from(absent)) as usize)
            .ok_or(status::BAD_STATE)
    }

    #[cfg(ferrix_kernel_memory = "retyped")]
    fn vmo_give_back(_: &Process, _: &[u64; 6]) -> Result<usize, Errno> {
        Err(status::NOT_SUPPORTED)
    }

    #[cfg_attr(
        ferrix_personality = "user",
        expect(
            clippy::too_many_lines,
            reason = "the lift's calls, one arm each, as the native table's dispatch"
        )
    )]
    pub(in super::super) fn call(
        call: NativeCall,
        process: &Process,
        a: &[u64; 6],
    ) -> Result<usize, Errno> {
        match call {
            NativeCall::DebugWrite => debug_write(process, a),
            NativeCall::DebugRead => debug_read(process, a),
            NativeCall::ObjectKind => {
                use ferrix_native_abi::lift::{KIND_CHANNEL, KIND_OTHER, KIND_PORT, KIND_VMO};
                let handle = Handle(u32::try_from(a[0]).map_err(|_| status::BAD_HANDLE)?);
                process.with_handles(|table| {
                    let (object, rights) = table.get(handle).map_err(table_error)?;
                    let kind = match object {
                        Object::Vmo(_) => KIND_VMO,
                        Object::Port(_) => KIND_PORT,
                        Object::Channel(_) => KIND_CHANNEL,
                        _ => KIND_OTHER,
                    };
                    Ok(((kind << 32) | u64::from(rights.0)) as usize)
                })
            }
            NativeCall::ThreadAffinity => {
                let mut words = [0_u64; ferrix_sched::WORDS];
                let wanted = a[2] as usize;
                if wanted > words.len() {
                    return Err(status::INVALID_ARGS);
                }
                let raw = copy_in(process, a[1], wanted * 8)?;
                for (word, bytes) in words.iter_mut().zip(raw.as_chunks::<8>().0) {
                    *word = u64::from_le_bytes(*bytes);
                }
                let task = if a[0] == 0 {
                    crate::sched::current().ok_or(status::BAD_STATE)?
                } else {
                    let handle = Handle(u32::try_from(a[0]).map_err(|_| status::BAD_HANDLE)?);
                    let thread = process.with_handles(|table| {
                        let (object, rights) = table.get(handle).map_err(table_error)?;
                        managed_thread(object, rights)
                    })?;
                    if thread.has_ended() || !thread.in_region() {
                        return Err(status::BAD_STATE);
                    }
                    thread.task().ok_or(status::BAD_STATE)?
                };
                let set = ferrix_sched::CpuSet::from_words(words);
                let _ = crate::sched::set_affinity(&task, &set).map_err(|why| match why {
                    #[cfg(ferrix_schedule = "edf")]
                    crate::sched::AffinityRefusal::Reserved => status::ALREADY_BOUND,
                    _ => status::INVALID_ARGS,
                })?;
                Ok(0)
            }
            NativeCall::BootstrapMove => {
                let target = Handle(u32::try_from(a[0]).map_err(|_| status::BAD_HANDLE)?);
                let private = Handle(u32::try_from(a[1]).map_err(|_| status::BAD_HANDLE)?);
                let mine = process.region().ok_or(status::BAD_STATE)?;
                let to = process.with_handles(|table| {
                    let (object, rights) = table.get(target).map_err(table_error)?;
                    let Object::Process(to) = object else {
                        return Err(status::WRONG_TYPE);
                    };
                    // The creator's, not a mere look at it.
                    if !rights.contains(Rights::SUPERVISE) {
                        return Err(status::ACCESS_DENIED);
                    }
                    Ok(to.clone())
                })?;
                let to = to
                    .control()
                    .and_then(|control| control.host())
                    .ok_or(status::BAD_STATE)?;
                // Within its partition: never out of the region it was given in.
                if !to
                    .core()
                    .region()
                    .is_some_and(|theirs| alloc::sync::Arc::ptr_eq(theirs, mine))
                {
                    return Err(status::ACCESS_DENIED);
                }
                crate::syscall::native::give_bootstrap_from(process, to.core(), private, a[2] == 0)
            }
            NativeCall::SpaceWindow => {
                let space = crate::syscall::native::lift_space(process, a[0], Rights::MAP)?;
                space
                    .space()
                    .open_window()
                    .map(|()| 0)
                    .map_err(crate::syscall::native::lift_space_status)
            }
            NativeCall::SpacePlace => {
                use ferrix_native_abi::lift::{PLACE_EXECUTE, PLACE_MOST, PLACE_WRITE};
                let count = a[3] as usize;
                if count == 0 || count > PLACE_MOST {
                    return Err(status::INVALID_ARGS);
                }
                // Copied in before any lock (W5).
                let raw = copy_in(process, a[2], count * 16)?;
                let mut entries = [(0_u64, 0_u64, false, false); PLACE_MOST];
                for (slot, bytes) in entries.iter_mut().zip(raw.as_chunks::<16>().0) {
                    let (first, second) = bytes.split_at(8);
                    let first =
                        u64::from_le_bytes(first.try_into().map_err(|_| status::INVALID_ARGS)?);
                    let second =
                        u64::from_le_bytes(second.try_into().map_err(|_| status::INVALID_ARGS)?);
                    *slot = (
                        first & !0xfff,
                        second,
                        first & PLACE_WRITE != 0,
                        first & PLACE_EXECUTE != 0,
                    );
                }
                let entries = entries.get(..count).ok_or(status::INVALID_ARGS)?;
                let any_execute = entries.iter().any(|entry| entry.3);
                let on_space = if any_execute {
                    Rights::MAP | Rights::EXECUTE
                } else {
                    Rights::MAP
                };
                let space = crate::syscall::native::lift_space(process, a[0], on_space)?;
                let (vmo, held) =
                    crate::syscall::native::lift_vmo(process, a[1], Rights::MAP | Rights::READ)?;
                let (done, refusal) = space.charging_owner(|| {
                    space.space().place(
                        &vmo,
                        held.contains(Rights::WRITE),
                        held.contains(Rights::EXECUTE),
                        entries,
                    )
                });
                match refusal {
                    Some(why) if done == 0 => Err(crate::syscall::native::lift_space_status(why)),
                    _ => Ok(done),
                }
            }
            NativeCall::ThreadYield => {
                crate::sched::yield_now();
                Ok(0)
            }
            NativeCall::ClockRead => clock_read(process, a[0]),
            NativeCall::ThreadReserve => thread_reserve(process, a),
            NativeCall::VmoGiveBack => vmo_give_back(process, a),
            NativeCall::RandomFill => {
                if a[1] > MOST {
                    return Err(status::INVALID_ARGS);
                }
                let mut bytes = [0_u8; MOST as usize];
                let out = bytes.get_mut(..a[1] as usize).ok_or(status::INVALID_ARGS)?;
                crate::random::fill(out);
                uaccess::copy_to_user(process.caller_space(), a[0], out)
                    .map_err(|_| status::FAULT)?;
                Ok(0)
            }
            NativeCall::ConsoleRead => {
                holds(process, a[0], &Object::Console, Rights::READ)?;
                if a[2] > MOST {
                    return Err(status::INVALID_ARGS);
                }
                let mut bytes = [0_u8; MOST as usize];
                let mut got = 0;
                while got < a[2] as usize {
                    let Some(byte) = crate::arch::read_console_byte() else {
                        break;
                    };
                    let Some(slot) = bytes.get_mut(got) else {
                        break;
                    };
                    *slot = byte;
                    got += 1;
                }
                let read = bytes.get(..got).ok_or(status::INVALID_ARGS)?;
                uaccess::copy_to_user(process.caller_space(), a[1], read)
                    .map_err(|_| status::FAULT)?;
                Ok(got)
            }
            _ => Err(Errno::ENOSYS),
        }
    }
}

// `ClockRead`'s arm for the wall clock is written as `1`, the question's number.
const _: () = assert!(
    ferrix_native_abi::lift::CLOCK_REALTIME_SECONDS == 1,
    "clock_read's wall-clock arm is written as 1"
);
