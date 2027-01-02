//! A test image of a native service's unit (`docs/microkernel/NATIVE-SERVICES.md` §2,
//! NS-4a): `test-services`' archive alone carries it, as two units of one service. It
//! never ships in a product image.
//!
//! It reads its start (`partmgr`'s `services.rs` says its form), checks that it holds the
//! SERVICE row and nothing else (L.object.389: its job, the debug log it cannot duplicate,
//! its handed images sealed and not writable, its channel ends), and says so. A unit
//! holding a link's `from` end is the front: it sends its start's number on the link and
//! wants the same number back, then ends with status 3, which ends the whole service. A
//! unit holding a `to` end is the back: it answers with its own start's number, then says
//! it is alive every 50 ms until it is ended. So an old back still running after a new
//! start, or a channel of an old start in a new unit's hands, shows in the lines.
//!
//! Each of the two then asks for the kernel log: the back, which the row's `log` link names,
//! is given it, and the front is refused.
//!
//! A unit with no link is the flooder (NS-12, L.object.404): after its check it writes to
//! the debug log as fast as it can for three seconds, then sleeps until it is ended; the
//! kernel's flood check says what it took and refused.
//!
//! A unit with no link and a handed image is the hog: it takes what memory there is but for
//! [`LEFT`], holds it for three seconds and ends, so that what needs more cannot start beside
//! it meanwhile (`heavy.rs`, `test-services-short`).

#![no_std]
#![no_main]

use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::Requested;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::Job;
use ferrix_rt::native::pending::Protection;
use ferrix_rt::native::vmo::Vmo;
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// The start's first bytes, as the manager writes them.
const START: [u8; 8] = *b"FXUNIT01";
/// Bytes of the start's head.
const HEAD: usize = 16;
/// Bytes a channel end takes.
const END: usize = 33;

/// The monotonic clock, in nanoseconds.
fn now() -> u64 {
    ferrix_rt::native::lift_calls::clock_read(Kernel, 0).unwrap_or(0)
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(start): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    if start
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .is_err()
    {
        return 2;
    }
    let mut bytes = [0_u8; HEAD + 8 * END];
    let mut handles = [Handle::INVALID; 16];
    let Ok(got) = start.read(&mut bytes, &mut handles) else {
        return 4;
    };
    let log = handles.get(1).copied().unwrap_or(Handle::INVALID);
    ferrix_rt::log::use_debug_log(log);
    if bytes.get(..8) != Some(&START[..]) {
        ferrix_rt::notice!("service-probe  FAILED: its start is not a unit's");
        return 5;
    }
    let generation = bytes
        .get(8..12)
        .and_then(|four| <[u8; 4]>::try_from(four).ok())
        .map_or(0, u32::from_le_bytes);
    let handed = usize::from(bytes.get(12).copied().unwrap_or(0));
    let ends = usize::from(bytes.get(13).copied().unwrap_or(0));
    let take = |index: usize| {
        OwnedHandle::from_raw(
            Kernel,
            handles.get(index).copied().unwrap_or(Handle::INVALID),
        )
    };
    // The SERVICE row: job, log, handed images, channel ends, and nothing more.
    let holds_row = got.handles == 2 + handed + ends;
    let job = Job::from_owned(take(0));
    let job_works = job.create_child().is_ok();
    let log_held = core::mem::ManuallyDrop::new(take(1));
    let log_alone = log_held.duplicate(Requested::Same).is_err();
    let mut images_sealed = true;
    for index in 0..handed {
        let image = Vmo::from_owned(take(2 + index));
        let mut digest = [0_u8; 32];
        images_sealed &= image.digest(&mut digest).is_ok() && image.write(&[0], 0).is_err();
    }
    let mut front: Option<Channel<Kernel>> = None;
    let mut back: Option<Channel<Kernel>> = None;
    let mut network: Option<Channel<Kernel>> = None;
    for index in 0..ends {
        let side = bytes.get(HEAD + index * END + 32).copied().unwrap_or(2);
        let end = Channel::from_owned(take(2 + handed + index));
        // 0 a link's `from` end, 1 its `to`, 2 the unit's network end (NS-6a), kept unused.
        match side {
            0 => front = Some(end),
            1 => back = Some(end),
            _ => network = Some(end),
        }
    }
    let role = match (&front, &back) {
        (Some(_), _) => "front",
        (None, Some(_)) => "back",
        (None, None) if handed > 0 => "hog",
        (None, None) => "flood",
    };
    if network.is_some() {
        ferrix_rt::notice!("service-probe  {role} start {generation}: holds its network end");
    }
    if holds_row && job_works && log_alone && images_sealed {
        ferrix_rt::notice!(
            "service-probe  {role} start {generation}: holds its job, the log alone, {handed} sealed images and {ends} channels: the SERVICE row"
        );
    } else {
        ferrix_rt::notice!(
            "service-probe  FAILED: {role} start {generation}: row {holds_row}, job {job_works}, log {log_alone}, images {images_sealed}"
        );
    }
    if front.is_some() || back.is_some() {
        kernel_log(role, generation, log, job.as_owned().raw());
    }
    if let Some(link) = front {
        maps_share(role, generation);
        wall_clock(role, generation);
        return run_front(&link, generation);
    }
    if let Some(link) = back {
        run_back(&link, generation);
        return 0;
    }
    if handed > 0 {
        run_hog();
        return 0;
    }
    rates_held(&job, generation);
    run_flood(log);
    0
}

/// The kernel log through this unit's debug log handle (L.object.435, 436): every line from
/// the first kept, their numbers only rising, this unit's own among them as the kernel's
/// word and when it was written, and none of a unit's without its number, though this one
/// says two lines at once; a line cut to the room there is, and room for less than its head
/// and another kind of handle refused. Or the refusal, said.
fn kernel_log(role: &str, generation: u32, log: Handle, job: Handle) {
    use ferrix_native_abi::types::LogLine;
    use ferrix_rt::native::Error;
    let read = |seq: u64, room: &mut [u8]| {
        ferrix_rt::native::lift_calls::debug_read(Kernel, log, seq, room)
    };
    let before = now() / 1000;
    ferrix_rt::notice!("service-probe  {role} start {generation}: two\nservice-probe  unsigned");
    let after = now() / 1000;
    let mut bytes = [0_u8; 512];
    let (mut next, mut count, mut mine) = (0_u64, 0_u32, None);
    let (mut rising, mut unsigned) = (true, false);
    let end = loop {
        match read(next, &mut bytes) {
            Ok(length) => {
                let Some((line, text)) = bytes.get(..length).and_then(LogLine::decode) else {
                    break Ok("a line without its head");
                };
                rising &= line.seq >= next;
                next = line.seq + 1;
                count += 1;
                unsigned |= line.is_kernels() && text.starts_with(b"service-probe");
                if line.is_kernels() && holds(text, b": two ") && holds(text, role.as_bytes()) {
                    let whole = line.length as usize == text.len();
                    let timely = (before..=after).contains(&line.usec);
                    mine = Some((line.seq, line.length, whole && timely));
                }
            }
            Err(Error::ShouldWait) => break Ok("its end"),
            Err(why) => break Err(why),
        }
    };
    let own = mine.is_some_and(|(seq, length, whole)| {
        let cut = read(seq, bytes.get_mut(..LogLine::BYTES + 4).unwrap_or_default());
        let said = cut
            .ok()
            .and_then(|size| bytes.get(..size))
            .and_then(LogLine::decode);
        whole && said.is_some_and(|(line, text)| line.length == length && text.len() == 4)
    });
    let short = read(0, bytes.get_mut(..LogLine::BYTES - 1).unwrap_or_default());
    let other = ferrix_rt::native::lift_calls::debug_read(Kernel, job, 0, &mut bytes);
    let refused = short == Err(Error::InvalidArgs) && other == Err(Error::WrongType);
    match end {
        Ok("its end") if count > 0 && own && rising && !unsigned && refused => {
            ferrix_rt::notice!(
                "service-probe  {role} start {generation}: reads the kernel log to its end, its own line in it"
            );
        }
        Ok(end) => ferrix_rt::notice!(
            "service-probe  FAILED: {role} start {generation}: the kernel log to {end}: {count} lines, own {own}, rising {rising}, unsigned {unsigned}, refused {refused}"
        ),
        Err(why) => ferrix_rt::notice!(
            "service-probe  {role} start {generation}: the kernel log refused: {why:?}"
        ),
    }
}

/// Whether `text` holds `part`.
fn holds(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|window| window == part)
}

/// The wall clock, `CLOCK_READ` 1 (NATIVE-SERVICES.md §8, NS-11a, L.object.421), read
/// between two readings of the monotonic clock, so that the row can hold its answer to the
/// second against the offset the boot set: or its refusal, said.
fn wall_clock(role: &str, generation: u32) {
    let before = now();
    let wall = ferrix_rt::native::lift_calls::clock_read(
        Kernel,
        ferrix_native_abi::lift::CLOCK_REALTIME_SECONDS,
    );
    let after = now();
    match wall {
        Ok(seconds) => ferrix_rt::notice!(
            "service-probe  {role} start {generation}: wall clock {seconds} s between monotonic {before} and {after} ns"
        ),
        Err(why) => ferrix_rt::notice!(
            "service-probe  {role} start {generation}: wall clock refused: {why:?}"
        ),
    }
}

/// The flooder's own job's debug-log rate, which the manager set, may not be raised from
/// inside the unit, and a child job the unit makes may not be given a rate of its own
/// (L.object.401, ledger 11694 J1): either would let one service past its row.
fn rates_held(job: &Job<Kernel>, generation: u32) {
    let raised = job
        .set_debug_rate(ferrix_native_abi::types::SERVICE_LOG_RATE_MAX)
        .is_ok();
    let child_rated = job
        .create_child()
        .is_ok_and(|child| child.set_debug_rate(1024).is_ok());
    if raised {
        ferrix_rt::notice!("service-probe  FAILED: flood: its own job's debug-log rate raised");
    }
    if child_rated {
        ferrix_rt::notice!("service-probe  FAILED: flood: its child job's debug-log rate set");
    }
    if !raised && !child_rated {
        ferrix_rt::notice!(
            "service-probe  flood start {generation}: its own job's debug-log rate not raised, its child job's not set"
        );
    }
}

/// What the hog gives back of what it took: enough for what the machine's other programs ask
/// in three seconds, and half of what `heavy.rs` needs. Until it is given back there is none,
/// and the kernel may kill another program for that (finding F-173).
const LEFT: usize = 4 << 20;

/// Wait `nanos` on `pause`, which nobody writes to.
fn rest(pause: &Channel<Kernel>, nanos: u64) {
    let until = Deadline::At(now().saturating_add(nanos));
    let _ = pause.wait_one(Signals::READABLE, until);
}

/// Take memory until there is not a page more, give [`LEFT`] of it back, hold the rest for
/// three seconds, and let it go by ending.
fn run_hog() {
    const PAGE: usize = 4096;
    const WHOLE: usize = 4 << 20;
    static FILL: [u8; 256 << 10] = [1; 256 << 10];
    // Made first: afterwards there is no memory for it.
    let Ok((pause, _other)) = ferrix_rt::native::channel::create(Kernel) else {
        return;
    };
    // Linux is given all that is left soon after the services start, and could not start
    // without it: what this takes is what is left beside that.
    rest(&pause, 1_500_000_000);
    let Ok(back) = ferrix_rt::native::vmo::create(Kernel, LEFT) else {
        return;
    };
    for piece in 0..LEFT / FILL.len() {
        let _ = back.write(&FILL, (piece * FILL.len()) as u64);
    }
    let mut held: [Option<Vmo<Kernel>>; 256] = [const { None }; 256];
    let mut taken = 0_usize;
    // Whole pieces first, and then by the page what no piece fits in.
    for slot in &mut held {
        let Ok(vmo) = ferrix_rt::native::vmo::create(Kernel, WHOLE) else {
            break;
        };
        let pieces = (0..WHOLE / FILL.len())
            .take_while(|piece| vmo.write(&FILL, (piece * FILL.len()) as u64).is_ok())
            .count();
        let from = pieces * FILL.len() / PAGE;
        let pages = (from..WHOLE / PAGE)
            .take_while(|page| vmo.write(&[1], (page * PAGE) as u64).is_ok())
            .count();
        taken += from + pages;
        *slot = Some(vmo);
        if from + pages < WHOLE / PAGE {
            break;
        }
    }
    drop(back);
    ferrix_rt::notice!("service-probe  hog: holds {taken} pages");
    rest(&pause, 3_000_000_000);
    ferrix_rt::notice!("service-probe  hog: lets go");
    drop(held);
}

/// Write to the debug log as fast as it will be asked for three seconds, then sleep. What
/// was taken and refused is the kernel's to say (its flood check): a line of this unit's
/// own after the flood could come after the boot's end.
fn run_flood(log: Handle) {
    const LINE: &[u8] =
        b"service-probe  flood: a line written as fast as the debug log is asked to take it\n";
    // Half a second first, so that every unit of a row of many has said its own lines
    // before any floods the services' share (d11t-ns12-share-1: two of eight were refused).
    if let Ok((pause, _other)) = ferrix_rt::native::channel::create(Kernel) {
        let _ = pause.wait_one(
            Signals::READABLE,
            Deadline::At(now().saturating_add(500_000_000)),
        );
    }
    let start = now();
    while now().saturating_sub(start) < 3_000_000_000 {
        let _ = ferrix_rt::native::lift_calls::debug_write(Kernel, log, LINE);
    }
    let Ok((quiet, _other)) = ferrix_rt::native::channel::create(Kernel) else {
        return;
    };
    let _ = quiet.wait_one(Signals::READABLE, Deadline::Never);
}

/// One VMO mapped twice by a unit, once through a duplicate of its handle: a word stored
/// through one mapping reads back through the other, since `vmo_map` maps shared (the
/// coordinator's case for a native unit under `max`).
fn maps_share(role: &str, generation: u32) {
    const PAGE: usize = 4096;
    let Ok(vmo) = ferrix_rt::native::vmo::create(Kernel, PAGE) else {
        ferrix_rt::notice!("service-probe  FAILED: {role} start {generation}: no VMO");
        return;
    };
    let Ok(twin) = vmo.as_owned().duplicate(Requested::Same) else {
        ferrix_rt::notice!("service-probe  FAILED: {role} start {generation}: no duplicate");
        return;
    };
    let twin = Vmo::from_owned(twin);
    let (Ok(first), Ok(second)) = (
        vmo.map(None, PAGE, Protection::ReadWrite, 0),
        twin.map(None, PAGE, Protection::ReadWrite, 0),
    ) else {
        ferrix_rt::notice!("service-probe  FAILED: {role} start {generation}: a mapping refused");
        return;
    };
    let word = 0x5EED_0000_u64 + u64::from(generation);
    let at_first = core::ptr::with_exposed_provenance_mut::<u64>(first);
    let at_second = core::ptr::with_exposed_provenance::<u64>(second);
    // SAFETY: `first` is the address `vmo_map` just returned for a fresh read-write mapping
    // of one whole page, page-aligned, which nothing else in this process names.
    unsafe { core::ptr::write_volatile(at_first, word) };
    // SAFETY: `second` is a read-write mapping of a whole page of the same VMO, just made,
    // page-aligned; a volatile read of its first word reads what the page holds.
    let seen = unsafe { core::ptr::read_volatile(at_second) };
    if first != second && seen == word {
        ferrix_rt::notice!(
            "service-probe  {role} start {generation}: one VMO mapped twice shares its pages"
        );
    } else {
        ferrix_rt::notice!(
            "service-probe  FAILED: {role} start {generation}: two mappings of one VMO at {first:#x} and {second:#x} read {seen:#x}, not {word:#x}"
        );
    }
}

/// Send the start's number, want it back, then end the service.
fn run_front(link: &Channel<Kernel>, generation: u32) -> i32 {
    if link.write(&generation.to_le_bytes()).is_err() {
        ferrix_rt::notice!(
            "service-probe  FAILED: front start {generation}: its link took nothing"
        );
        return 6;
    }
    let deadline = Deadline::At(now().saturating_add(2_000_000_000));
    let _ = link.wait_one(Signals::READABLE | Signals::PEER_CLOSED, deadline);
    let mut answer = [0_u8; 4];
    let mut none = [Handle::INVALID; 0];
    match link.read(&mut answer, &mut none) {
        Ok(_) if u32::from_le_bytes(answer) == generation => {
            ferrix_rt::notice!(
                "service-probe  front start {generation}: answered by start {generation}, on a channel of this start"
            );
        }
        Ok(_) => ferrix_rt::notice!(
            "service-probe  FAILED: front start {generation}: answered by start {}",
            u32::from_le_bytes(answer)
        ),
        Err(_) => ferrix_rt::notice!("service-probe  FAILED: front start {generation}: no answer"),
    }
    // Long enough for the back to say it is alive, then the service's end.
    let _ = link.wait_one(
        Signals::PEER_CLOSED,
        Deadline::At(now().saturating_add(200_000_000)),
    );
    ferrix_rt::notice!("service-probe  front start {generation}: ending, status 3");
    3
}

/// Answer the front with this start's number, then say it is alive until ended.
fn run_back(link: &Channel<Kernel>, generation: u32) {
    let _ = link.wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never);
    let mut asked = [0_u8; 4];
    let mut none = [Handle::INVALID; 0];
    if link.read(&mut asked, &mut none).is_ok() {
        let _ = link.write(&generation.to_le_bytes());
    }
    ferrix_rt::notice!("service-probe  back start {generation}: up");
    // A channel nobody writes: waiting on it is a sleep to its deadline.
    let Ok((quiet, _other)) = ferrix_rt::native::channel::create(Kernel) else {
        return;
    };
    for _ in 0..400 {
        let _ = quiet.wait_one(
            Signals::READABLE,
            Deadline::At(now().saturating_add(50_000_000)),
        );
        ferrix_rt::notice!("service-probe  back start {generation}: alive");
    }
}
