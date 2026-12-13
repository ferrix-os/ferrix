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
    let mut armed = false;
    let mut generation = KEY_CONTROL;
    let mut witnessed = false;
    let mut receive = |deadline, generation, armed: &mut bool| -> Result<bool, Step> {
        let Some((port, line)) = irq else {
            return Ok(false);
        };
        match port.wait(deadline) {
            Ok(packet) if packet.key == generation => *armed = false,
            Ok(packet) if packet.key == KEY_INTERRUPT => {
                line.ack().map_err(|_| Step::Ring)?;
                if !witnessed {
                    let _ = control.write(b"FX-IRQ01");
                    witnessed = true;
                }
            }
            Ok(_) => {}
            Err(Error::TimedOut) => return Ok(false),
            Err(_) => return Err(Step::Ring),
        }
        Ok(true)
    };
    let mut session: Option<Channel<Kernel>> = None;
    let mut rx = ferrix_netring::batch::Batch::default();
    let mut tx = ferrix_netring::batch::Batch::default();
    // Each aligned frame fits a single page and uses two descriptors
    // including the header. Slots remain reserved until their own completion.
    let slots = u32::from(adapter.card.info().queue_size / 2)
        .min(ENTRIES)
        .min(16);
    if slots == 0 {
        return Err(Step::Device);
    }
    let mask = (1u32 << slots) - 1;
    let mut free = mask;
    let mut recent_io = false;
    let mut backoff = 100_000u64;
    let mut dropped = 0u64;
    let mut reported = 0u64;
    let mut events = [Event::Sent { id: 0 }; 32];
    let mut burst = 0u8;
    let mut busy_turns = 0u8;
    'pump: loop {
        // Never stay suppressed across a peer change or more than four
        // bounded turns. Every pass below drains both queues.
        if burst > 0 {
            burst -= 1;
            if burst == 0 || session.is_none() {
                let _ = adapter.card.end_burst();
                burst = 0;
            }
        }
        // The blocking wait already took one packet. Avoid an empty
        // port syscall on each RX, TX and idle pass. Under sustained
        // traffic, bound the gap between dequeues to four turns. IRQs
        // coalesce until their packet is taken and acknowledged.
        busy_turns = busy_turns.saturating_add(1);
        if irq.is_some() && (busy_turns >= 4 || session.is_none()) {
            busy_turns = 0;
            for _ in 0..2 {
                if !receive(Deadline::At(0), generation, &mut armed)? {
                    break;
                }
            }
        }
        if session.is_none() {
            let mut msg = [0u8; 8];
            let mut handle = [Handle::INVALID];
            match control.read(&mut msg, &mut handle) {
                Ok(m) if m.bytes == 8 && m.handles == 1 && &msg == b"FX-PEER1" => {
                    let peer = Channel::from_owned(OwnedHandle::from_raw(Kernel, handle[0]));
                    match peer.write(&adapter.card.info().mac) {
                        Ok(()) => {
                            // A queued notification for a closed peer cannot
                            // disarm its replacement's one-shot wait.
                            generation = generation.checked_add(1).ok_or(Step::Ring)?;
                            armed = false;
                            session = Some(peer);
                            tx.clear();
                            reported = 0;
                        }
                        Err(Error::PeerClosed) => continue,
                        _ => return Err(Step::Ring),
                    }
                }
                Err(ReadError::Failed(Error::ShouldWait)) => {}
                _ => return Err(Step::Ended),
            }
        }
        let count = adapter.drain(&mut events, 16).map_err(|_| Step::Device)?;
        for event in events.iter().take(count) {
            match *event {
                Event::Sent { id } => {
                    let slot = u32::try_from(id).map_err(|_| Step::Device)?;
                    if slot >= slots || free & (1u32 << slot) != 0 {
                        return Err(Step::Device);
                    }
                    free |= 1u32 << slot;
                }
                Event::Received {
                    buffer,
                    offset,
                    len,
                } => {
                    if let Some(out) = rx.reserve(len as usize) {
                        adapter.read_receive(offset, out);
                    } else {
                        dropped = dropped.saturating_add(1);
                    }
                    adapter.release(buffer).map_err(|_| Step::Device)?;
                }
            }
        }
        if irq.is_some() && burst == 0 && count >= 4 && session.is_some() {
            adapter.card.begin_burst();
            burst = 4;
        }
        if count != 0 {
            backoff = 100_000;
        }
        if rx.count() > 0 {
            match session
                .as_ref()
                .map_or(Err(Error::PeerClosed), |link| link.write(rx.bytes()))
            {
                Ok(()) => {}
                Err(e @ (Error::ShouldWait | Error::PeerClosed)) => {
                    if e == Error::PeerClosed {
                        session = None;
                    }
                    dropped = dropped.saturating_add(rx.count() as u64);
                }
                _ => return Err(Step::Ended),
            }
            rx.clear();
        }
        let Some(link) = session.as_ref() else {
            if burst > 0 {
                burst = 0;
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
        };
        // An Ethernet frame is at least 14 bytes. A short counter message
        // is internal to this dedicated channel and is never transmitted.
        if dropped != reported && link.write(&dropped.to_le_bytes()).is_ok() {
            reported = dropped;
        }
        let before = free;
        while free != 0 {
            let Some(frame) = tx.take_frame() else {
                match link.read(tx.buffer(), &mut []) {
                    Ok(data) if tx.decode(data.bytes) => continue,
                    Err(ReadError::Failed(Error::ShouldWait)) => break,
                    Err(ReadError::Failed(Error::PeerClosed)) => {
                        session = None;
                        continue 'pump;
                    }
                    _ => return Err(Step::Ring),
                }
            };
            let slot = free.trailing_zeros();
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
            free &= !(1u32 << slot);
        }
        if before != free {
            recent_io = true;
            continue;
        }
        if count == 0 {
            let now =
                ferrix_rt::native::lift_calls::clock_read(Kernel, 0).map_err(|_| Step::Ring)?;
            if let Some((port, _)) = irq {
                if burst > 0 {
                    burst = 0;
                    if adapter.card.end_burst() {
                        continue;
                    }
                }
                // Both queues share entry zero. A packet arriving
                // between drain and wait is retained by the bound port.
                if !armed && free != 0 {
                    link.wait_async(port, Signals::READABLE | Signals::PEER_CLOSED, generation)
                        .map_err(|_| Step::Ring)?;
                    armed = true;
                }
                // Recovery deadline for a missed notification. No new
                // channel subscription on timeout or interrupt.
                busy_turns = 0;
                let _ = receive(
                    Deadline::At(now.saturating_add(100_000_000)),
                    generation,
                    &mut armed,
                )?;
                continue;
            }
            // This NIC has no MSI-X. Keep bursts responsive and bound the
            // extra receive latency after a quiet spell to eight milliseconds.
            if recent_io || free != mask {
                backoff = 100_000;
            }
            let delay = backoff;
            backoff = backoff.saturating_mul(2).min(8_000_000);
            recent_io = false;
            let deadline = Deadline::At(now.saturating_add(delay));
            let wake = if free == 0 {
                Signals::PEER_CLOSED
            } else {
                Signals::READABLE | Signals::PEER_CLOSED
            };
            let _ = link.wait_one(wake, deadline);
        }
    }
}
