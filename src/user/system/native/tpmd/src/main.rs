//! tpmd, the TPM service (`docs/microkernel/TPM-SEALED-KEYS.md` §4): the one
//! process that reaches the TPM after the loader. The partition manager starts
//! it from the description's TPM row with the TPM's device (the kernel kept it
//! from `devmgr`), maps its locality-0 aperture, and answers each linked unit
//! about the unit's own slot: whether it holds a sealed object, its secret if
//! this boot's PCR 4, 7 and 9 are the seal's, a new seal, random bytes. It
//! sends only `ferrix-tpm2`'s fixed sequences: no unit can make it send a
//! command of its own. It is QM (an assumption of use, M8 N.6's shape); what
//! keeps every other program from the TPM is the item's.
//!
//! Its start, on the bootstrap channel the manager holds the other end of:
//! `TPMDSTRT` with the debug log's handle and the TPM's device; then, for each
//! start of a unit that has a `tpm` link, a [`Grant`] with the link's far end.
//! The writer of the first message is the manager, by K6's stamp; a grant from
//! any other job is refused by name. On a link, only messages K6 says a process
//! of the grant's job wrote are answered; every other is refused and said.
//!
//! A seal under an operator's update key (§14, NS-14) names PCR 4 and 7 and the
//! key, not PCR 9: it is released by the operator's approval of this boot's PCR 9
//! at an epoch the TPM's counter bounds, which the holder passes along in its
//! `UNSEAL`. Every check of an approval is the TPM's; this service holds no
//! signature code. The epoch counter is defined at the first seal under a key,
//! and raised one step at a time when the holder asks.
//!
//! One thread; one request a link a turn, so that no unit holds the TPM from
//! another. No heap.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU64, Ordering};

use ferrix_blkring::control::Block as Window;
use ferrix_driver::mmio::Block;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::{Channel, ReadError};
use ferrix_rt::native::device::Device;
use ferrix_rt::native::error::Error as NativeError;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_tpm2::crb::{Clock, Crb, Registers};
use ferrix_tpm2::policy::{self, APPROVAL_BYTES};
use ferrix_tpm2::{Approval, COUNTER_INDEX, DIGEST, Error, Point, SEAL_PCRS, Tpm};
use ferrix_tpmlink::{
    ANSWER_MOST, Answer, GRANT_BYTES, Grant, KEY_BYTES, PAYLOAD_MOST, REQUEST_MOST, Request,
    SECRET_MOST, SLOTS, STATE_PCRS, StateBody, Status,
};

// The link carries the approval whole, in the format the TPM's crate reads.
const _: () = assert!(
    ferrix_tpmlink::APPROVAL_BYTES == APPROVAL_BYTES,
    "the link carries an approval whole"
);

ferrix_rt::entry!(main);

/// The first message's bytes.
const START: &[u8; 8] = b"TPMDSTRT";
/// The first message's handles: the debug log, the TPM's device.
const START_HANDLES: usize = 2;
/// The most links at once: one a slot.
const MOST_LINKS: usize = SLOTS as usize;
/// The persistent handle of slot 0; slot `s` is this plus `s`: the top of the storage
/// hierarchy's range TCG leaves to operating systems (`ferrix_tpm2::PERSISTENT_AVAILABLE`,
/// TCG's handle registry v1.9 Table 12), away from its start where other systems' tools
/// put theirs.
const SLOT_BASE: u32 = 0x8100_FF00;
/// The largest aperture taken: locality 0's page (ledger 11632 T4); a buffer
/// outside it would have to be named here first.
const APERTURE_MOST: u64 = 0x1000;
/// Port keys.
const KEY_START: u64 = 1;
const KEY_LINK: u64 = 0x100;

/// The commands this service has started at the TPM: each a write of `CTRL_START`'s bit,
/// which is how a CRB command begins. Said after the service comes up and after each
/// answer, so that a row can compare them with the commands the TPM itself received after
/// the kernel started (TPM-SEALED-KEYS.md section 9, R2): none but these.
static COMMANDS: AtomicU64 = AtomicU64::new(0);

/// Say [`COMMANDS`].
fn say_commands() {
    ferrix_rt::notice!(
        "tpmd     {} commands started at the TPM so far",
        COMMANDS.load(Ordering::Relaxed)
    );
}

/// The aperture, mapped, as the CRB interface reads it.
struct Mapped(Block);

impl Registers for Mapped {
    fn read(&mut self, offset: usize) -> u32 {
        self.0
            .read::<u32>(u32::try_from(offset).unwrap_or(u32::MAX))
    }

    fn write(&mut self, offset: usize, value: u32) {
        if offset == ferrix_tpm2::crb::CTRL_START && value & 1 == 1 {
            let _ = COMMANDS.fetch_add(1, Ordering::Relaxed);
        }
        self.0
            .write::<u32>(u32::try_from(offset).unwrap_or(u32::MAX), value);
    }

    fn copy_out(&mut self, offset: usize, out: &mut [u8]) {
        for (at, byte) in (offset..).zip(out.iter_mut()) {
            *byte = self.0.read::<u8>(u32::try_from(at).unwrap_or(u32::MAX));
        }
    }

    fn copy_in(&mut self, offset: usize, bytes: &[u8]) {
        for (at, byte) in (offset..).zip(bytes.iter()) {
            self.0
                .write::<u8>(u32::try_from(at).unwrap_or(u32::MAX), *byte);
        }
    }
}

/// The monotonic clock, and a pause of a millisecond on a port nothing
/// queues on.
struct Monotonic(Port<Kernel>);

impl Clock for Monotonic {
    fn now(&mut self) -> u64 {
        ferrix_rt::linux::monotonic_nanos().unwrap_or(u64::MAX)
    }

    fn pause(&mut self) {
        let until = self.now().saturating_add(1_000_000);
        let _ = self.0.wait(Deadline::At(until));
    }
}

/// One unit's link: its end, its slot, and the job whose messages it answers.
struct Link {
    channel: Channel<Kernel>,
    slot: u8,
    job: u64,
}

type Service = Tpm<Crb<Mapped, Monotonic>>;

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(start) = bootstrap else {
        return 1;
    };
    if start
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .is_err()
    {
        return 2;
    }
    let mut bytes = [0_u8; 8];
    let mut handles = [Handle::INVALID; START_HANDLES];
    let Ok((got, writer)) = start.read_attested(&mut bytes, &mut handles) else {
        return 3;
    };
    if got.handles != START_HANDLES || bytes.get(..got.bytes) != Some(&START[..]) {
        return 4;
    }
    let [log, device] = handles;
    ferrix_rt::log::use_debug_log(log);
    let manager = writer.job;
    // Held for as long as tpmd runs: the device the mapping is of.
    let device = Device::from_owned(OwnedHandle::from_raw(Kernel, device));
    let Some(mut tpm) = open(&device) else {
        ferrix_rt::notice!("tpmd     the TPM's aperture could not be mapped: nothing is sealed");
        return 5;
    };
    match tpm.permanent() {
        Ok(bits) => ferrix_rt::notice!("tpmd     up: TPMA_PERMANENT {bits:#x}"),
        Err(why) => ferrix_rt::notice!("tpmd     up, but the TPM did not answer: {why:?}"),
    }
    say_commands();
    let Ok(port) = port::create(Kernel) else {
        return 6;
    };
    let wake = Signals::READABLE | Signals::PEER_CLOSED;
    if start.wait_async(&port, wake, KEY_START).is_err() {
        return 7;
    }
    let mut links: [Option<Link>; MOST_LINKS] = [const { None }; MOST_LINKS];
    loop {
        let Ok(packet) = port.wait(Deadline::Never) else {
            continue;
        };
        if packet.key == KEY_START {
            if !take_grants(&start, manager, &mut links, &port) {
                ferrix_rt::notice!("tpmd     the manager's channel closed");
                return 0;
            }
            if start.wait_async(&port, wake, KEY_START).is_err() {
                return 8;
            }
            continue;
        }
        let index = usize::try_from(packet.key.wrapping_sub(KEY_LINK)).unwrap_or(usize::MAX);
        let Some(place) = links.get_mut(index) else {
            continue;
        };
        let keep = place.as_ref().is_some_and(|link| serve(link, &mut tpm));
        say_commands();
        let armed = keep
            && place.as_ref().is_some_and(|link| {
                link.channel
                    .wait_async(&port, wake, KEY_LINK + index as u64)
                    .is_ok()
            });
        if !armed {
            *place = None;
        }
    }
}

/// The TPM behind `device`'s first aperture, if it is locality 0's and maps.
fn open(device: &Device<Kernel>) -> Option<Service> {
    let aperture = device.aperture(0).ok()?;
    if aperture.len == 0 || aperture.len > APERTURE_MOST {
        ferrix_rt::notice!(
            "tpmd     an aperture of {:#x} bytes is not locality 0's",
            aperture.len
        );
        return None;
    }
    let length = u32::try_from(aperture.len).ok()?;
    let window = Window {
        phys: aperture.phys,
        offset: 0,
        length,
    };
    let block = Block::map(device, &window).ok()?;
    let clock = Monotonic(port::create(Kernel).ok()?);
    let crb = Crb::new(
        Mapped(block),
        clock,
        aperture.phys,
        usize::try_from(length).ok()?,
    );
    Some(Tpm::new(crb))
}

/// Every grant the start channel holds, each from the manager's job alone.
/// False once the manager's end has gone.
fn take_grants(
    start: &Channel<Kernel>,
    manager: u64,
    links: &mut [Option<Link>; MOST_LINKS],
    port: &Port<Kernel>,
) -> bool {
    loop {
        let mut bytes = [0_u8; GRANT_BYTES];
        let mut handles = [Handle::INVALID; 1];
        let (got, writer) = match start.read_attested(&mut bytes, &mut handles) {
            Ok(read) => read,
            Err(ReadError::Failed(NativeError::ShouldWait)) => return true,
            Err(_) => return false,
        };
        let end = handles
            .first()
            .copied()
            .filter(|_| got.handles == 1)
            .map(|handle| Channel::from_owned(OwnedHandle::from_raw(Kernel, handle)));
        if writer.job != manager {
            ferrix_rt::notice!(
                "tpmd     a grant from job {} refused: not the manager's",
                writer.job
            );
            continue;
        }
        let grant = match Grant::decode(bytes.get(..got.bytes).unwrap_or(&[])) {
            Ok(grant) => grant,
            Err(why) => {
                ferrix_rt::notice!("tpmd     a malformed grant refused: {why:?}");
                continue;
            }
        };
        let Some(channel) = end else {
            ferrix_rt::notice!("tpmd     link {}'s grant carried no channel", grant.link);
            continue;
        };
        let index = usize::from(grant.slot);
        // A later grant for a slot supersedes the earlier: the manager ends a
        // service's jobs before it starts it again (R1), and a message the
        // old job queued is refused by its stamp.
        let armed = channel
            .wait_async(
                port,
                Signals::READABLE | Signals::PEER_CLOSED,
                KEY_LINK + index as u64,
            )
            .is_ok();
        if let Some(place) = links.get_mut(index) {
            *place = armed.then_some(Link {
                channel,
                slot: grant.slot,
                job: grant.job,
            });
        }
        ferrix_rt::notice!("tpmd     link {} holds slot {}", grant.link, grant.slot);
    }
}

/// One request on `link`, answered. False when its other end has gone.
fn serve(link: &Link, tpm: &mut Service) -> bool {
    let mut bytes = [0_u8; REQUEST_MOST];
    let mut handles = [Handle::INVALID; 1];
    let (got, writer) = match link.channel.read_attested(&mut bytes, &mut handles) {
        Ok(read) => read,
        Err(ReadError::Failed(NativeError::ShouldWait)) => return true,
        Err(_) => return false,
    };
    for handle in handles.iter().take(got.handles) {
        drop(OwnedHandle::from_raw(Kernel, *handle));
    }
    let mut payload = [0_u8; PAYLOAD_MOST];
    let (status, length) = if writer.job == link.job {
        match Request::decode(bytes.get(..got.bytes).unwrap_or(&[])) {
            Ok(request) => answer(&request, link.slot, tpm, &mut payload),
            Err(_) => (Status::Refused, 0),
        }
    } else {
        ferrix_rt::notice!(
            "tpmd     slot {}: a request from job {} refused, not the holder's",
            link.slot,
            writer.job
        );
        (Status::Refused, 0)
    };
    let mut out = [0_u8; ANSWER_MOST];
    let reply = Answer {
        status,
        payload: payload.get(..length).unwrap_or(&[]),
    };
    // The payload is cleared whatever is sent: a secret stays here no longer.
    let sent = reply
        .encode(&mut out)
        .ok()
        .and_then(|length| out.get(..length))
        .is_some_and(|message| link.channel.write(message).is_ok());
    payload.fill(0);
    out.fill(0);
    sent
}

/// What `request` comes to, for a link that holds `slot`: its status, and the
/// payload's length in `payload`.
fn answer(
    request: &Request<'_>,
    slot: u8,
    tpm: &mut Service,
    payload: &mut [u8],
) -> (Status, usize) {
    let handle = SLOT_BASE + u32::from(slot);
    let asked = match *request {
        Request::State { slot: asked }
        | Request::Unseal { slot: asked, .. }
        | Request::Seal { slot: asked, .. }
        | Request::RaiseEpoch { slot: asked, .. } => Some(asked),
        Request::Random { .. } => None,
    };
    if asked.is_some_and(|asked| asked != slot) {
        return (Status::Refused, 0);
    }
    let approved = matches!(
        *request,
        Request::Unseal {
            approval: Some(_),
            ..
        }
    );
    let done = match *request {
        Request::State { .. } => state(tpm, handle, payload),
        Request::Unseal { approval: None, .. } => tpm.unseal(handle, SEAL_PCRS, payload),
        Request::Unseal {
            approval: Some(approval),
            ..
        } => unseal_approved(tpm, handle, slot, approval, payload),
        Request::Seal {
            replace,
            update_key,
            secret,
            ..
        } => seal(tpm, (handle, slot), replace, update_key, secret).map(|()| 0),
        Request::RaiseEpoch { to, .. } => raise_epoch(tpm, slot, to).map(|()| 0),
        Request::Random { count } => {
            let count = usize::from(count);
            payload
                .get_mut(..count)
                .ok_or(Error::TooLong)
                .and_then(|room| tpm.random(room))
                .map(|()| count)
        }
    };
    match done {
        Ok(length) => (Status::Done, length),
        Err(Error::NotReleased) => {
            say_pcrs(tpm, slot);
            (Status::NotReleased, 0)
        }
        Err(Error::Malformed) if approved => (Status::NotReleased, 0),
        Err(Error::Withheld(step)) => {
            ferrix_rt::notice!(
                "tpmd     slot {slot}: not released: the TPM refused the approval at {step:?}; nothing deleted"
            );
            (Status::NotReleased, 0)
        }
        Err(Error::Absent) => (Status::Empty, 0),
        Err(Error::Occupied) => (Status::Occupied, 0),
        Err(Error::OwnerAuthSet) => (Status::OwnerAuthSet, 0),
        Err(Error::Refused | Error::TooLong) => (Status::Refused, 0),
        Err(why) => {
            ferrix_rt::notice!("tpmd     slot {slot}: the TPM did not do it: {why:?}");
            (Status::Failed, 0)
        }
    }
}

/// [`Request::State`]: whether the slot is sealed, and PCR 4, 7, 9.
fn state(tpm: &mut Service, handle: u32, payload: &mut [u8]) -> Result<usize, Error> {
    let sealed = tpm.present(handle)?;
    let mut pcrs = [[0_u8; DIGEST]; STATE_PCRS];
    let _ = tpm.pcrs(SEAL_PCRS, &mut pcrs)?;
    let epoch = tpm.counter()?.unwrap_or(0);
    let body = StateBody {
        sealed,
        pcrs,
        epoch,
    }
    .encode();
    let room = payload.get_mut(..body.len()).ok_or(Error::TooLong)?;
    room.copy_from_slice(&body);
    Ok(body.len())
}

/// [`Request::Seal`]: the slot's object replaced first when asked; under the
/// update key when one is given, the epoch counter defined first if it is not.
fn seal(
    tpm: &mut Service,
    (handle, slot): (u32, u8),
    replace: bool,
    update_key: Option<&[u8]>,
    secret: &[u8],
) -> Result<(), Error> {
    if secret.len() > SECRET_MOST {
        return Err(Error::TooLong);
    }
    let key = match update_key {
        Some(bytes) => Some(point(bytes).ok_or(Error::Refused)?),
        None => None,
    };
    let reference = policy::slot_policy_ref(slot).ok_or(Error::Refused)?;
    if key.is_some() {
        let had = tpm.counter()?;
        let epoch = tpm.ensure_counter()?;
        if had.is_none_or(|count| count == 0) {
            ferrix_rt::notice!(
                "tpmd     the epoch counter defined at {COUNTER_INDEX:#010x}, at epoch {epoch}"
            );
        }
    }
    if replace && tpm.present(handle)? {
        tpm.evict(handle)?;
        ferrix_rt::notice!(
            "tpmd     slot {:#x}: its sealed object replaced, as asked",
            handle
        );
    }
    match key {
        Some(key) => {
            tpm.seal_authorized(handle, secret, &key, &reference)?;
            ferrix_rt::notice!(
                "tpmd     slot {slot}: sealed under the update key, PCR 4 and 7, policyRef {}",
                core::str::from_utf8(&reference).unwrap_or("?")
            );
            Ok(())
        }
        None => tpm.seal(handle, secret, SEAL_PCRS),
    }
}

/// An update key's point from its [`KEY_BYTES`].
fn point(bytes: &[u8]) -> Option<Point> {
    if bytes.len() != KEY_BYTES {
        return None;
    }
    let (x, y) = bytes.split_at(KEY_BYTES / 2);
    Some(Point {
        x: x.try_into().ok()?,
        y: y.try_into().ok()?,
    })
}

/// [`Request::Unseal`] with an approval: passed to the TPM as it came. One
/// that is not an approval's bytes is not released, nothing deleted.
fn unseal_approved(
    tpm: &mut Service,
    handle: u32,
    slot: u8,
    approval: &[u8],
    out: &mut [u8],
) -> Result<usize, Error> {
    let reference = policy::slot_policy_ref(slot).ok_or(Error::Refused)?;
    let Ok(approval) = Approval::decode(approval) else {
        ferrix_rt::notice!("tpmd     slot {slot}: not released: the approval is malformed");
        return Err(Error::Malformed);
    };
    tpm.unseal_authorized(handle, &approval, &reference, out)
}

/// [`Request::RaiseEpoch`]: the counter at `to` already, or raised one step to
/// it; further is refused, so that a marker withdraws one epoch at a time.
fn raise_epoch(tpm: &mut Service, slot: u8, to: u64) -> Result<(), Error> {
    let now = tpm.counter()?.ok_or(Error::Absent)?;
    if now >= to {
        return Ok(());
    }
    if now.checked_add(1) != Some(to) {
        ferrix_rt::notice!(
            "tpmd     slot {slot}: the epoch is {now}, and {to} is more than one step: refused"
        );
        return Err(Error::Refused);
    }
    let raised = tpm.increment_counter()?;
    ferrix_rt::notice!(
        "tpmd     slot {slot}: the epoch raised from {now} to {raised}, as asked: older approvals are withdrawn"
    );
    Ok(())
}

/// A mismatch said with this boot's PCR 4, 7 and 9, for the operator.
fn say_pcrs(tpm: &mut Service, slot: u8) {
    let mut pcrs = [[0_u8; DIGEST]; STATE_PCRS];
    if tpm.pcrs(SEAL_PCRS, &mut pcrs).is_err() {
        ferrix_rt::notice!("tpmd     slot {slot}: not released, and the PCRs could not be read");
        return;
    }
    let [four, seven, nine] = pcrs;
    ferrix_rt::notice!(
        "tpmd     slot {slot}: not released: this boot's PCR 4 {:02x?}.., 7 {:02x?}.., 9 {:02x?}.. are not the seal's",
        four.get(..8).unwrap_or(&[]),
        seven.get(..8).unwrap_or(&[]),
        nine.get(..8).unwrap_or(&[])
    );
}
