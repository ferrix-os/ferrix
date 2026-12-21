//! A private Ethernet frame channel for a Linux-free BIOS appliance.
//! Bounded transmit batches. RX descriptors never cross the channel.
use super::*;

pub(super) fn serve(link: &Channel<Kernel>, nic: &Device<Kernel>) -> Result<(), Step> {
    let info = nic.info().map_err(|_| Step::Identity)?;
    if !VIRTIO_NET_IDS.contains(&info.device_id) || info.msix_table_size > 1 {
        return Err(Step::Identity);
    }
    let irq = info.msix_table_size == 1;
    let mut regs = registers(nic, &info, !irq)?;
    let port = port::create(Kernel).map_err(|_| Step::Ring)?;
    // Own the interrupt outside the adapter. Draining a busy queue must
    // not acknowledge a packet still occupying the binding's port slot.
    let interrupt = regs.interrupt.take();
    if let Some(line) = &interrupt {
        line.bind(&port, KEY_INTERRUPT)
            .map_err(|_| Step::Registers)?;
    }
    let mut adapter = bring_up(nic, regs, &port)?;
    let outcome = pump(
        &mut adapter,
        link,
        interrupt.as_ref().map(|line| (&port, line)),
    );
    let _ = adapter.card.shutdown();
    outcome
}

fn pump(
    adapter: &mut Adapter,
    control: &Channel<Kernel>,
    irq: Option<(&Port<Kernel>, &Interrupt<Kernel>)>,
) -> Result<(), Step> {
    // Each aligned frame fits a single page and uses two descriptors
    // including the header. Slots remain reserved until their own completion.
    let slots = u32::from(adapter.card.info().queue_size / 2)
        .min(ENTRIES)
        .min(16);
    if slots == 0 {
        return Err(Step::Device);
    }
    let mask = (1u32 << slots) - 1;

    let mut state = Pump {
        control,
        irq,
        slots,
        mask,
        free: mask,
        session: None,
        rx: Default::default(),
        tx: Default::default(),
        armed: false,
        generation: KEY_CONTROL,
        witnessed: false,
        recent_io: false,
        backoff: 100_000,
        dropped: 0,
        reported: 0,
        burst: 0,
        busy_turns: 0,
    };
    let mut events = [Event::Sent { id: 0 }; 32];
    loop {
        state.tick(adapter)?;
        if state.session.is_none() && !state.attach(adapter)? {
            continue;
        }
        let count = state.drain(adapter, &mut events)?;
        if state.session.is_none() {
            if state.burst > 0 {
                state.burst = 0;
                if adapter.card.end_burst() {
                    continue;
                }
            }
            // The ring remains live during a web process restart. Continue
            // returning buffers and accounting for frames without a reader.
            let now =
                ferrix_rt::native::lift_calls::clock_read(Kernel, 0).map_err(|_| Step::Ring)?;
            let _ = control.wait_one(
                Signals::READABLE | Signals::PEER_CLOSED,
                Deadline::At(now.saturating_add(1_000_000)),
            );
            continue;
        }
        if !state.transmit(adapter)? && count == 0 {
            state.idle(adapter)?;
        }
    }
}

struct Pump<'a> {
    control: &'a Channel<Kernel>,
    irq: Option<(&'a Port<Kernel>, &'a Interrupt<Kernel>)>,
    slots: u32,
    mask: u32,
    free: u32,
    session: Option<Channel<Kernel>>,
    rx: ferrix_netring::batch::Batch,
    tx: ferrix_netring::batch::Batch,
    armed: bool,
    generation: u64,
    witnessed: bool,
    recent_io: bool,
    backoff: u64,
    dropped: u64,
    reported: u64,
    burst: u8,
    busy_turns: u8,
}

impl Pump<'_> {
    fn receive(&mut self, deadline: Deadline) -> Result<bool, Step> {
        let Some((port, line)) = self.irq else {
            return Ok(false);
        };
        match port.wait(deadline) {
            Ok(packet) if packet.key == self.generation => self.armed = false,
            Ok(packet) if packet.key == KEY_INTERRUPT => {
                line.ack().map_err(|_| Step::Ring)?;
                if !self.witnessed {
                    let _ = self.control.write(b"FX-IRQ01");
                    self.witnessed = true;
                }
            }
            Ok(_) => {}
            Err(Error::TimedOut) => return Ok(false),
            Err(_) => return Err(Step::Ring),
        }
        Ok(true)
    }
    fn tick(&mut self, adapter: &mut Adapter) -> Result<(), Step> {
        // Never stay suppressed across a peer change or more than four
        // bounded turns. Every pass below drains both queues.
        if self.burst > 0 {
            self.burst -= 1;
            if self.burst == 0 || self.session.is_none() {
                let _ = adapter.card.end_burst();
                self.burst = 0;
            }
        }
        // The blocking wait already took one packet. Avoid an empty
        // port syscall on each RX, TX and idle pass. Under sustained
        // traffic, bound the gap between dequeues to four turns. IRQs
        // coalesce until their packet is taken and acknowledged.
        self.busy_turns = self.busy_turns.saturating_add(1);
        if self.irq.is_some() && (self.busy_turns >= 4 || self.session.is_none()) {
            self.busy_turns = 0;
            for _ in 0..2 {
                if !self.receive(Deadline::At(0))? {
                    break;
                }
            }
        }

        Ok(())
    }
    // False requests a fresh turn after losing a candidate peer.
    fn attach(&mut self, adapter: &Adapter) -> Result<bool, Step> {
        let mut msg = [0u8; 8];
        let mut handle = [Handle::INVALID];
        match self.control.read(&mut msg, &mut handle) {
            Ok(m) if m.bytes == 8 && m.handles == 1 && &msg == b"FX-PEER1" => {
                let peer = Channel::from_owned(OwnedHandle::from_raw(Kernel, handle[0]));
                match peer.write(&adapter.card.info().mac) {
                    Ok(()) => {
                        // A queued notification for a closed peer cannot
                        // disarm its replacement's one-shot wait.
                        self.generation = self.generation.checked_add(1).ok_or(Step::Ring)?;
                        self.armed = false;
                        self.session = Some(peer);
                        self.tx.clear();
                        self.reported = 0;
                    }
                    Err(Error::PeerClosed) => return Ok(false),
                    _ => return Err(Step::Ring),
                }
            }
            Err(ReadError::Failed(Error::ShouldWait)) => {}
            _ => return Err(Step::Ended),
        }

        Ok(true)
    }
    fn drain(&mut self, adapter: &mut Adapter, events: &mut [Event]) -> Result<usize, Step> {
        let count = adapter.drain(events, 16).map_err(|_| Step::Device)?;
        for event in events.iter().take(count) {
            match *event {
                Event::Sent { id } => {
                    let slot = u32::try_from(id).map_err(|_| Step::Device)?;
                    if slot >= self.slots || self.free & (1u32 << slot) != 0 {
                        return Err(Step::Device);
                    }
                    self.free |= 1u32 << slot;
                }
                Event::Received {
                    buffer,
                    offset,
                    len,
                } => {
                    if let Some(out) = self.rx.reserve(len as usize) {
                        adapter.read_receive(offset, out);
                    } else {
                        self.dropped = self.dropped.saturating_add(1);
                    }
                    adapter.release(buffer).map_err(|_| Step::Device)?;
                }
            }
        }
        if self.irq.is_some() && self.burst == 0 && count >= 4 && self.session.is_some() {
            adapter.card.begin_burst();
            self.burst = 4;
        }
        if count != 0 {
            self.backoff = 100_000;
        }
        if self.rx.count() > 0 {
            match self
                .session
                .as_ref()
                .map_or(Err(Error::PeerClosed), |link| link.write(self.rx.bytes()))
            {
                Ok(()) => {}
                Err(e @ (Error::ShouldWait | Error::PeerClosed)) => {
                    if e == Error::PeerClosed {
                        self.session = None;
                    }
                    self.dropped = self.dropped.saturating_add(self.rx.count() as u64);
                }
                _ => return Err(Step::Ended),
            }
            self.rx.clear();
        }

        Ok(count)
    }
    // A closed channel or a submitted batch starts another turn immediately.
    fn transmit(&mut self, adapter: &mut Adapter) -> Result<bool, Step> {
        let Some(link) = self.session.as_ref() else {
            return Ok(true);
        };
        // An Ethernet frame is at least 14 bytes. A short counter message
        // is internal to this dedicated channel and is never transmitted.
        if self.dropped != self.reported && link.write(&self.dropped.to_le_bytes()).is_ok() {
            self.reported = self.dropped;
        }
        let before = self.free;
        while self.free != 0 {
            let Some(frame) = self.tx.take_frame() else {
                // The one-shot port registration reserves a packet for
                // input or peer closure. Until it arrives, a watchdog
                // pass need only service the device and buffered frames.
                if self.armed {
                    break;
                }
                match link.read(self.tx.buffer(), &mut []) {
                    Ok(data) if self.tx.decode(data.bytes) => continue,
                    Err(ReadError::Failed(Error::ShouldWait)) => break,
                    Err(ReadError::Failed(Error::PeerClosed)) => {
                        self.session = None;
                        return Ok(true);
                    }
                    _ => return Err(Step::Ring),
                }
            };
            let slot = self.free.trailing_zeros();
            let (offset, capacity) = adapter.transmit_slot(slot);
            if frame.len() > capacity as usize {
                return Err(Step::Ring);
            }
            adapter.write_transmit(offset, frame);
            adapter
                .submit(&Frame {
                    id: u64::from(slot),
                    offset,
                    len: frame.len() as u32,
                })
                .map_err(|_| Step::Device)?;
            self.free &= !(1u32 << slot);
        }
        if before != self.free {
            self.recent_io = true;
            return Ok(true);
        }

        Ok(false)
    }
    fn idle(&mut self, adapter: &mut Adapter) -> Result<(), Step> {
        let Some(link) = self.session.as_ref() else {
            return Ok(());
        };
        let now = ferrix_rt::native::lift_calls::clock_read(Kernel, 0).map_err(|_| Step::Ring)?;
        if let Some((port, _)) = self.irq {
            if self.burst > 0 {
                self.burst = 0;
                if adapter.card.end_burst() {
                    return Ok(());
                }
            }
            // Both queues share entry zero. A packet arriving
            // between drain and wait is retained by the bound port.
            if !self.armed && self.free != 0 {
                link.wait_async(
                    port,
                    Signals::READABLE | Signals::PEER_CLOSED,
                    self.generation,
                )
                .map_err(|_| Step::Ring)?;
                self.armed = true;
            }
            // Recovery deadline for a missed notification. No new
            // channel subscription on timeout or interrupt.
            self.busy_turns = 0;
            let _ = self.receive(Deadline::At(now.saturating_add(100_000_000)))?;
            return Ok(());
        }
        // This NIC has no MSI-X. Keep bursts responsive and bound the
        // extra receive latency after a quiet spell to eight milliseconds.
        if self.recent_io || self.free != self.mask {
            self.backoff = 100_000;
        }
        let delay = self.backoff;
        self.backoff = self.backoff.saturating_mul(2).min(8_000_000);
        self.recent_io = false;
        let deadline = Deadline::At(now.saturating_add(delay));
        let wake = if self.free == 0 {
            Signals::PEER_CLOSED
        } else {
            Signals::READABLE | Signals::PEER_CLOSED
        };
        let _ = link.wait_one(wake, deadline);

        Ok(())
    }
}
