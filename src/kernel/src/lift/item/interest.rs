//! Transient subscriber demand in primary linuxd. No settings writer,
//! device handles, log reader or ring-zero interface.
use super::{Channel, Errno, Kernel, OwnedHandle, SpinLock};
use ferrix_rt::interest::{self, Change, SOURCES};

struct State {
    stream: Option<Channel<Kernel>>,
    queued: [u32; SOURCES.len()],
    next: [u64; SOURCES.len()],
}
static DEMAND: SpinLock<State> = SpinLock::new(State {
    stream: None,
    queued: [0; SOURCES.len()],
    next: [0; SOURCES.len()],
});

pub(super) fn install(writer: OwnedHandle<Kernel>) {
    use ferrix_native_abi::rights::{Requested, Rights};
    let Ok(writer) = writer.replace(Requested::Exactly(Rights::WRITE)) else {
        return;
    };
    let mut state = DEMAND.lock();
    if state.stream.is_none() {
        state.stream = Some(Channel::from_owned(writer));
    }
}
/// Last successfully queued demand, never a delivery acknowledgement.
pub fn levels() -> Result<[u8; SOURCES.len()], Errno> {
    let state = DEMAND.lock();
    if state.stream.is_none() {
        return Err(Errno::ENODEV);
    }
    let now = ferrix_native::lift_calls::clock_read(Kernel, 0).map_err(|_| Errno::EIO)?;
    Ok(state.queued.map(|w| interest::active(w, now).unwrap_or(5)))
}
/// A single versioned request. Root authorization lives at the proc boundary.
pub fn submit(data: &[u8]) -> Result<usize, Errno> {
    let [b'L', b'V', 1, source, level, lo, hi] = data else {
        return Err(Errno::EINVAL);
    };
    let change = Change {
        source: usize::from(*source),
        level: *level,
        seconds: u32::from(u16::from_le_bytes([*lo, *hi])),
    };
    if change.seconds == 0 && change.level != 5 {
        return Err(Errno::EINVAL);
    }
    let mut state = DEMAND.lock();
    let now = ferrix_native::lift_calls::clock_read(Kernel, 0).map_err(|_| Errno::EIO)?;
    let word = change.lease(now).ok_or(Errno::EINVAL)?;
    let bytes = interest::request(change.source, word).ok_or(Errno::EINVAL)?;
    let next = *state.next.get(change.source).ok_or(Errno::EINVAL)?;
    let previous = *state.queued.get(change.source).ok_or(Errno::EINVAL)?;
    // A reset can immediately cut off a live lease. No repeated reset flood.
    if now < next && (word != 0 || previous == 0) {
        return Err(Errno::EAGAIN);
    }
    let stream = state.stream.as_ref().ok_or(Errno::ENODEV)?;
    stream.write(&bytes).map_err(|_| Errno::EBUSY)?;
    state.queued[change.source] = word;
    state.next[change.source] = now.saturating_add(250_000_000);
    Ok(data.len())
}
