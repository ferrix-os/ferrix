//! READY under a user kernel, and the calls channel it hands the driver
//! (`docs/INTEL-GPU.md` §16; `ferrix_chardevctl::calls`).
//!
//! A user kernel has retired the native calls a driver answers its
//! requests with (`docs/MICROKERNEL.md` §3), and the driver is no process
//! of `linuxd`'s, so the core can neither find its control in its handle
//! table nor reach its memory. So READY carries a second channel, and each
//! call is a CALL on it: one thread per control takes them in order,
//! answers each through the same functions the native calls run
//! ([`super::Driver`]), and writes one ANSWER. The rules are the calls':
//! a copy reaches the program only while its request waits, ids name
//! nothing once answered, a VMO must be handed with the rights the call
//! asks for. What changes is where the driver's side of a copy is: the
//! CALL's or the ANSWER's own bytes, never the driver's memory.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::convert::Infallible;

use ferrix_chardevctl::calls::{self, HANDED, MAX_BYTES, MAX_DATA};
use ferrix_chardevctl::message::Message;
use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::nr;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::status;

use crate::object::Object;
use crate::object::channel::{ChannelMessage, Endpoint, ReadError, Sender};
use crate::sched;
use crate::sync::SpinLock;
use crate::timer;
use crate::user::vmo::Vmo;

use super::{Control, DRIVER_RIGHTS, Driver, Way};

/// How long the calls thread sleeps before looking of its own accord.
const RECHECK_NANOS: u64 = 50_000_000;

/// A control whose calls thread has not yet taken it: its id, the control
/// and the core's end of its calls channel.
type Starting = (usize, Arc<Control>, Arc<Endpoint>);

/// Controls whose calls thread has not yet taken them, by id.
static STARTING: SpinLock<Vec<Starting>> = SpinLock::new(Vec::new());

/// Say READY for `count` nodes on `control`, with the driver's end of a new
/// calls channel, and start the thread that serves it; `false` if either
/// could not be done.
pub(super) fn ready(control: &Arc<Control>, count: u8) -> bool {
    let Ok((ours, theirs)) = Endpoint::pair() else {
        return false;
    };
    {
        let mut starting = STARTING.lock();
        if starting.try_reserve(1).is_err() {
            return false;
        }
        // NOALLOC: reserved above.
        starting.push((control.id, Arc::clone(control), ours));
    }
    if sched::spawn(
        "chardev calls",
        run,
        control.id,
        ferrix_sched::NICE_0_WEIGHT,
    )
    .is_err()
    {
        let _ = take(control.id);
        return false;
    }
    let encoded = Message::Ready(count).encode();
    let mut bytes = Vec::new();
    let mut given = Vec::new();
    if bytes.try_reserve_exact(encoded.as_bytes().len()).is_err()
        || given.try_reserve_exact(1).is_err()
    {
        return false;
    }
    // NOALLOC: reserved above.
    bytes.extend_from_slice(encoded.as_bytes());
    // NOALLOC: reserved above.
    given.push((Object::Channel(theirs), DRIVER_RIGHTS));
    control
        .kernel_end
        .write(Sender::KERNEL, bytes, 1, || Ok::<_, Infallible>(given))
        .is_ok()
}

fn take(id: usize) -> Option<(Arc<Control>, Arc<Endpoint>)> {
    let mut starting = STARTING.lock();
    let at = starting.iter().position(|(held, _, _)| *held == id)?;
    let (_, control, calls) = starting.remove(at);
    Some((control, calls))
}

/// One control's calls, until the driver lets go of the channel.
fn run(id: usize) {
    let Some((control, calls)) = take(id) else {
        return;
    };
    loop {
        match calls.read(MAX_BYTES, 1, false) {
            Ok(message) => {
                if !serve_one(&control, &calls, message) {
                    return;
                }
            }
            Err(ReadError::Empty) => {
                let deadline = timer::now_nanos().saturating_add(RECHECK_NANOS);
                let _ = calls.waiters().wait_until_deadline(
                    || {
                        calls
                            .signals()
                            .intersects(Signals::READABLE | Signals::PEER_CLOSED)
                    },
                    deadline,
                );
            }
            Err(_) => return,
        }
    }
}

/// Answer one CALL; `false` when the channel is to be let go of: bytes that
/// are no CALL, or an ANSWER that could not be written.
fn serve_one(control: &Arc<Control>, calls: &Endpoint, message: ChannelMessage) -> bool {
    let ChannelMessage { bytes, handles, .. } = message;
    // The one handle a CALL may carry is a VMO; anything else is let go of.
    let mut vmo = None;
    for (object, rights) in handles {
        match object {
            Object::Vmo(handed) if vmo.is_none() => vmo = Some((handed, rights)),
            other => crate::object::dispose([other]),
        }
    }
    let Some(answer) = answer(control, &bytes, vmo) else {
        crate::console::println!("  chardev  a CALL that did not decode; its channel is closed");
        return false;
    };
    calls
        .write(Sender::KERNEL, answer, 0, || {
            Ok::<Vec<_>, Infallible>(Vec::new())
        })
        .is_ok()
}

/// The ANSWER's bytes for one CALL; `None` for bytes that are no CALL.
fn answer(
    control: &Arc<Control>,
    bytes: &[u8],
    vmo: Option<(Arc<Vmo>, Rights)>,
) -> Option<Vec<u8>> {
    let (call, data) = calls::decode_call(bytes).ok()?;
    let driver = Lifted {
        control,
        vmo,
        data,
        out: RefCell::new(Vec::new()),
    };
    let registers = &call.registers;
    let result = match call.number as usize {
        nr::CHARDEV_REPLY => super::reply(&driver, registers),
        nr::CHARDEV_COPY_IN => super::copy(&driver, registers, Way::In),
        nr::CHARDEV_COPY_OUT => super::copy(&driver, registers, Way::Out),
        nr::CHARDEV_FILE => super::file_of(&driver, registers),
        nr::CHARDEV_DMABUF_INSTALL => super::dmabuf::install(&driver, registers),
        nr::CHARDEV_DMABUF_RESOLVE => super::dmabuf::resolve(&driver, registers),
        nr::CHARDEV_SYNC_INSTALL => super::sync::install(&driver, registers),
        nr::CHARDEV_SYNC_SIGNAL => super::sync::signal(&driver, registers),
        nr::CHARDEV_SYNC_RESOLVE => super::sync::resolve(&driver, registers),
        nr::CHARDEV_DMABUF_FENCE => super::dmabuf::fence(&driver, registers),
        _ => Err(status::NOT_SUPPORTED),
    };
    let value = match result {
        Ok(value) => i64::try_from(value).unwrap_or(i64::MAX),
        Err(errno) => i64::try_from(errno.as_return_value()).unwrap_or(i64::MIN),
    };
    let out = driver.out.into_inner();
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(calls::HEAD_BYTES + out.len())
        .ok()?;
    // NOALLOC: reserved above.
    bytes.resize(calls::HEAD_BYTES + out.len(), 0);
    let len = calls::encode_answer(value, &out, &mut bytes).ok()?;
    bytes.truncate(len);
    Some(bytes)
}

/// A CALL as the driver its functions answer: the control the channel is
/// for, the VMO the CALL carried, its data to read and the ANSWER's to
/// write.
struct Lifted<'a> {
    control: &'a Arc<Control>,
    vmo: Option<(Arc<Vmo>, Rights)>,
    data: &'a [u8],
    out: RefCell<Vec<u8>>,
}

impl Driver for Lifted<'_> {
    fn control(&self, _handle: u64) -> Result<Arc<Control>, Errno> {
        Ok(Arc::clone(self.control))
    }

    fn vmo(&self, handle: u64) -> Result<(Arc<Vmo>, Rights), Errno> {
        match (&self.vmo, handle) {
            (Some((vmo, rights)), HANDED) => Ok((Arc::clone(vmo), *rights)),
            _ => Err(status::BAD_HANDLE),
        }
    }

    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), Errno> {
        let at = usize::try_from(at).map_err(|_| status::FAULT)?;
        let from = self
            .data
            .get(at..at.checked_add(out.len()).ok_or(status::FAULT)?)
            .ok_or(status::FAULT)?;
        out.copy_from_slice(from);
        Ok(())
    }

    fn write(&self, at: u64, bytes: &[u8]) -> Result<(), Errno> {
        let at = usize::try_from(at).map_err(|_| status::FAULT)?;
        let end = at.checked_add(bytes.len()).ok_or(status::FAULT)?;
        if end > MAX_DATA {
            return Err(status::FAULT);
        }
        let mut out = self.out.borrow_mut();
        if out.len() < end {
            let more = end - out.len();
            out.try_reserve(more).map_err(|_| status::NO_MEMORY)?;
            // NOALLOC: reserved above.
            out.resize(end, 0);
        }
        out.get_mut(at..end)
            .ok_or(status::FAULT)?
            .copy_from_slice(bytes);
        Ok(())
    }
}
