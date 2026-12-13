//! Native Lode INTEREST fan-out. The control writer never holds a driver's
//! channel. Publication, device commands and log data have separate queues.
use super::Object as _;
use super::{
    Channel, Error, Kernel, OwnedHandle, Port, ReadError, Requested, Rights, Signals, Started,
    channel,
};
use ferrix_rt::interest::{self, SOURCES};
pub(super) const KEY: u64 = u64::MAX - 3;
use super::Deadline;

pub(super) struct Sink {
    index: usize,
    writer: Channel<Kernel>,
    last: u32,
    retry: u64,
    delay: u64,
}
impl Sink {
    pub(super) fn pair(name: &str) -> Option<(Self, OwnedHandle<Kernel>)> {
        let index = SOURCES.iter().position(|&s| s == name)?;
        let (writer, reader) = channel::create(Kernel).ok()?;
        let reader = reader
            .into_owned()
            .replace(Requested::Exactly(Rights::READ | Rights::TRANSFER))
            .ok()?;
        Some((
            Self {
                index,
                writer,
                last: 0,
                retry: 0,
                delay: 0,
            },
            reader,
        ))
    }
}
pub(super) struct Broker {
    input: Option<Channel<Kernel>>,
    leases: [u32; SOURCES.len()],
}
impl Broker {
    pub(super) fn open(parent: &Channel<Kernel>, port: &Port<Kernel>) -> Self {
        let input = (|| {
            let _ = ferrix_rt::log::debug_log()?;
            let (rx, tx) = channel::create(Kernel).ok()?;
            let writer = tx
                .into_owned()
                .replace(Requested::Exactly(Rights::WRITE | Rights::TRANSFER))
                .ok()?;
            rx.wait_async(port, Signals::READABLE | Signals::PEER_CLOSED, KEY)
                .ok()?;
            parent.write_with(interest::DOOR, [writer]).ok()?;
            Some(rx)
        })();
        Self {
            input,
            leases: [0; SOURCES.len()],
        }
    }
    pub(super) fn receive(&mut self, port: &Port<Kernel>) {
        let Some(rx) = &self.input else {
            return;
        };
        let mut buf = [0; 9];
        for _ in 0..8 {
            match rx.read(&mut buf, &mut []) {
                Ok(msg) => {
                    let now = ferrix_rt::linux::monotonic_nanos().unwrap_or_default();
                    if let Some((id, word)) =
                        interest::parse_request(buf.get(..msg.bytes).unwrap_or_default(), now)
                        && let Some(slot) = self.leases.get_mut(id)
                    {
                        *slot = word;
                    }
                }
                Err(ReadError::Failed(Error::ShouldWait)) => break,
                _ => {
                    self.input = None;
                    self.leases.fill(0);
                    return;
                }
            }
        }
        if rx
            .wait_async(port, Signals::READABLE | Signals::PEER_CLOSED, KEY)
            .is_err()
        {
            self.input = None;
            self.leases.fill(0);
        }
    }
    /// Retry a full queue with the newest value only. A driver restart
    /// starts with an empty delivery state and the original absolute expiry.
    pub(super) fn publish(
        &mut self,
        started: &mut [Option<Started>],
        mut until: Deadline,
    ) -> Deadline {
        let mut now = None;
        for entry in started.iter_mut().flatten() {
            if entry.dead {
                entry.interest = None;
                continue;
            }
            let Some(sink) = &mut entry.interest else {
                continue;
            };
            let Some(&word) = self.leases.get(sink.index) else {
                continue;
            };
            if word == sink.last {
                sink.retry = 0;
                sink.delay = 0;
                continue;
            }
            let at =
                *now.get_or_insert_with(|| ferrix_rt::linux::monotonic_nanos().unwrap_or_default());
            let effective = if interest::active(word, at).is_some() {
                word
            } else {
                0
            };
            if effective == 0 && interest::active(sink.last, at).is_none() {
                sink.last = word;
                sink.retry = 0;
                sink.delay = 0;
                continue;
            }
            if at >= sink.retry {
                match sink.writer.write(&interest::frame(effective)) {
                    Ok(()) => {
                        sink.last = word;
                        sink.retry = 0;
                        sink.delay = 0;
                        continue;
                    }
                    Err(Error::ShouldWait) => {
                        sink.delay = sink
                            .delay
                            .saturating_mul(2)
                            .clamp(50_000_000, 1_000_000_000);
                        sink.retry = at.saturating_add(sink.delay);
                    }
                    Err(_) => {
                        entry.interest = None;
                        continue;
                    }
                }
            }
            until = Deadline::At(match until {
                Deadline::At(end) => end.min(sink.retry),
                Deadline::Never => sink.retry,
            });
        }
        until
    }
}
