//! A test image of a native service's unit (`docs/microkernel/NATIVE-SERVICES.md` §2,
//! NS-4a): `test-services`' archive alone carries it, as two units of one service. It
//! never ships in a product image.
//!
//! It reads its start (`partmgr`'s `services.rs` says its form), checks that it holds the
//! SERVICE row and nothing else (L.object.381: its job, the debug log it cannot duplicate,
//! its handed images sealed and not writable, its channel ends), and says so. A unit
//! holding a link's `from` end is the front: it sends its start's number on the link and
//! wants the same number back, then ends with status 3, which ends the whole service. A
//! unit holding a `to` end is the back: it answers with its own start's number, then says
//! it is alive every 50 ms until it is ended. So an old back still running after a new
//! start, or a channel of an old start in a new unit's hands, shows in the lines.
//!
//! A unit with no link is the flooder (NS-12, L.object.404): after its check it writes to
//! the debug log as fast as it can for three seconds, counting what the kernel takes and
//! refuses, says so once the log takes a line again, then sleeps until it is ended.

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
    for index in 0..ends {
        let side = bytes.get(HEAD + index * END + 32).copied().unwrap_or(2);
        let end = Channel::from_owned(take(2 + handed + index));
        if side == 0 {
            front = Some(end);
        } else {
            back = Some(end);
        }
    }
    let role = match (&front, &back) {
        (Some(_), _) => "front",
        (None, Some(_)) => "back",
        (None, None) => "flood",
    };
    if holds_row && job_works && log_alone && images_sealed {
        ferrix_rt::notice!(
            "service-probe  {role} start {generation}: holds its job, the log alone, {handed} sealed images and {ends} channels: the SERVICE row"
        );
    } else {
        ferrix_rt::notice!(
            "service-probe  FAILED: {role} start {generation}: row {holds_row}, job {job_works}, log {log_alone}, images {images_sealed}"
        );
    }
    if let Some(link) = front {
        maps_share(role, generation);
        return run_front(&link, generation);
    }
    if let Some(link) = back {
        run_back(&link, generation);
        return 0;
    }
    run_flood(log, generation);
    0
}

/// Write to the debug log as fast as it will be asked for three seconds, then say what was
/// taken and refused, then sleep.
fn run_flood(log: Handle, generation: u32) {
    const LINE: &[u8] =
        b"service-probe  flood: a line written as fast as the debug log is asked to take it\n";
    let start = now();
    let (mut taken, mut refused) = (0_u64, 0_u64);
    while now().saturating_sub(start) < 3_000_000_000 {
        match ferrix_rt::native::lift_calls::debug_write(Kernel, log, LINE) {
            Ok(()) => taken = taken.saturating_add(LINE.len() as u64),
            Err(_) => refused = refused.saturating_add(LINE.len() as u64),
        }
    }
    let Ok((quiet, _other)) = ferrix_rt::native::channel::create(Kernel) else {
        return;
    };
    let mut said = [0_u8; 160];
    let mut text = Text {
        bytes: &mut said,
        at: 0,
    };
    let _ = core::fmt::Write::write_fmt(
        &mut text,
        format_args!(
            "service-probe  flood start {generation}: {taken} bytes taken and {refused} refused in 3 s\n"
        ),
    );
    let length = text.at;
    // The log is spent: wait until it takes the line, a second at a time, then sleep.
    for _ in 0..30 {
        if ferrix_rt::native::lift_calls::debug_write(
            Kernel,
            log,
            said.get(..length).unwrap_or(&[]),
        )
        .is_ok()
        {
            break;
        }
        let _ = quiet.wait_one(
            Signals::READABLE,
            Deadline::At(now().saturating_add(1_000_000_000)),
        );
    }
    let _ = quiet.wait_one(Signals::READABLE, Deadline::Never);
}

/// A line written into a fixed buffer, cut at its end.
struct Text<'a> {
    bytes: &'a mut [u8],
    at: usize,
}

impl core::fmt::Write for Text<'_> {
    fn write_str(&mut self, part: &str) -> core::fmt::Result {
        for &byte in part.as_bytes() {
            if let Some(slot) = self.bytes.get_mut(self.at) {
                *slot = byte;
                self.at = self.at.saturating_add(1);
            }
        }
        Ok(())
    }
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
