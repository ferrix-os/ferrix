//! `LiteEth`'s MAC (`litex,liteeth`), for the Linux-free web appliance alone.
//!
//! The kernel's supervisor starts this program as `net`, sends it the device
//! and then one packet channel for each web server it starts, as it does the
//! virtio-net driver (`virtio-net/src/wire.rs`, whose messages these are).
//! Frames are copied by the CPU between the channel and the MAC's own buffers:
//! the device never reaches memory, so nothing is pinned. Its interrupt wakes the
//! program; without one it is polled.
#![no_std]
#![no_main]

use ferrix_liteeth_driver::{MAC, Mac};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_netring::batch::Batch;
use ferrix_rt::native::channel::{Channel, ReadError};
use ferrix_rt::native::device::{Device, Interrupt};
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::{Deadline, Object, OwnedHandle};
use ferrix_rt::native::lift_calls;
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// The program: its status says where it stopped.
fn main(bootstrap: Bootstrap) -> i32 {
    let Some(control) = bootstrap else { return 1 };
    if control
        .wait_one(Signals::READABLE, Deadline::Never)
        .is_err()
    {
        return 1;
    }
    let mut tag = [0_u8; 8];
    let mut handle = [Handle::INVALID];
    let Ok(message) = control.read(&mut tag, &mut handle) else {
        return 1;
    };
    if message.handles != 1 || message.bytes != 8 || &tag != b"FX-WIRE2" {
        return 1;
    }
    let device = Device::from_owned(OwnedHandle::from_raw(Kernel, handle[0]));
    let Some(mut mac) = Mac::new(&device) else {
        return 2;
    };
    let Some(mut wake) = Wake::new(&device) else {
        return 8;
    };
    if wake.line.is_some() {
        mac.enable_interrupt();
    }
    serve(&control, mac, &mut wake)
}

/// The key of the interrupt's packets; a channel's are its count of sessions.
const KEY_INTERRUPT: u64 = u64::MAX;
/// The longest sleep once the interrupt has been seen to work, and before.
const TRUSTED: u64 = 5_000_000_000;
const UNTRUSTED: u64 = 1_000_000;

/// What the program sleeps on.
struct Wake {
    port: Port<Kernel>,
    line: Option<Interrupt<Kernel>>,
    /// The interrupt came and has not been acknowledged: its line is masked.
    fired: bool,
    /// It came at least once.
    seen: bool,
    /// The channel being waited for, and whether the port still will say so.
    session: u64,
    armed: bool,
    /// When the present sleep limit ends. Kept across packets, so that the clock
    /// is read once a limit and not once a packet.
    until: u64,
}

impl Wake {
    fn new(device: &Device<Kernel>) -> Option<Wake> {
        let port = port::create(Kernel).ok()?;
        let line = device
            .interrupt(0)
            .ok()
            .filter(|line| line.bind(&port, KEY_INTERRUPT).is_ok());
        Some(Wake {
            port,
            line,
            fired: false,
            seen: false,
            session: 0,
            armed: false,
            until: 0,
        })
    }

    /// Another channel is waited for from now on.
    fn renew(&mut self) {
        self.session += 1;
        self.armed = false;
    }

    /// Sleep until a frame arrives from either side, or for a while. The line
    /// is unmasked here, after the MAC was found empty: a frame that came
    /// since then still holds it high, so it is not lost.
    fn sleep(&mut self, control: &Channel<Kernel>, link: &Channel<Kernel>) -> Result<(), i32> {
        if !self.armed {
            link.wait_async(
                &self.port,
                Signals::READABLE | Signals::PEER_CLOSED,
                self.session,
            )
            .map_err(|_| 9)?;
            self.armed = true;
        }
        if self.fired
            && let Some(line) = &self.line
        {
            line.ack().map_err(|_| 10)?;
            self.fired = false;
            if !self.seen {
                self.seen = true;
                self.until = 0;
                let _ = control.write(b"FX-IRQ01");
            }
        }
        if self.until == 0 {
            let now = lift_calls::clock_read(Kernel, 0).map_err(|_| 7)?;
            let limit = if self.seen { TRUSTED } else { UNTRUSTED };
            self.until = now.saturating_add(limit);
        }
        match self.port.wait(Deadline::At(self.until)) {
            Ok(packet) if packet.key == KEY_INTERRUPT => self.fired = true,
            Ok(packet) if packet.key == self.session => self.armed = false,
            Ok(_) => {}
            Err(Error::TimedOut) => self.until = 0,
            Err(_) => return Err(11),
        }
        Ok(())
    }
}

/// Take the packet channel of the next web server, if one was started.
fn attach(control: &Channel<Kernel>) -> Result<Option<Channel<Kernel>>, i32> {
    let mut tag = [0_u8; 8];
    let mut handle = [Handle::INVALID];
    match control.read(&mut tag, &mut handle) {
        Ok(m) if m.bytes == 8 && m.handles == 1 && &tag == b"FX-PEER1" => {
            let peer = Channel::from_owned(OwnedHandle::from_raw(Kernel, handle[0]));
            match peer.write(&MAC) {
                Ok(()) => Ok(Some(peer)),
                Err(Error::PeerClosed) => Ok(None),
                Err(_) => Err(4),
            }
        }
        Err(ReadError::Failed(Error::ShouldWait)) => Ok(None),
        _ => Err(3),
    }
}

/// Carry frames until the supervisor goes.
fn serve(control: &Channel<Kernel>, mut mac: Mac, wake: &mut Wake) -> i32 {
    let mut session: Option<Channel<Kernel>> = None;
    let mut rx = Batch::default();
    let mut tx = Batch::default();
    let mut waiting = false; // a frame of `tx` may be left
    let mut single = false; // `tx` was a message of one frame
    let (mut dropped, mut lost, mut reported) = (0_u64, 0_u64, 0_u64);
    loop {
        if session.is_none() {
            match attach(control) {
                Ok(Some(peer)) => {
                    session = Some(peer);
                    wake.renew();
                    tx.clear();
                    waiting = false;
                    reported = 0;
                }
                Ok(None) => {}
                Err(status) => return status,
            }
        }
        let mut busy = false;
        while !rx.full() && mac.receive(&mut rx, &mut dropped) {
            busy = true;
        }
        if rx.count() > 0 {
            match session.as_ref().map(|link| link.write(rx.bytes())) {
                Some(Ok(())) => {}
                Some(Err(Error::PeerClosed)) => {
                    session = None;
                    wake.renew();
                }
                Some(Err(Error::ShouldWait)) | None => {
                    dropped = dropped.saturating_add(rx.count() as u64);
                }
                Some(Err(_)) => return 5,
            }
            rx.clear();
        }
        if let Some(link) = session.as_ref() {
            // Once a sleep limit: the MAC's own counts are slow to read.
            if wake.until == 0 {
                lost = mac.lost(dropped);
            }
            if lost != reported && link.write(&lost.to_le_bytes()).is_ok() {
                reported = lost;
            }
            let mut closed = false;
            while mac.ready() {
                if waiting && let Some(frame) = tx.take_frame() {
                    mac.send(frame);
                    busy = true;
                    continue;
                }
                waiting = false;
                // Still armed: the port has not said that anything came.
                if wake.armed {
                    break;
                }
                // One frame was all there was, most likely; if not, the port
                // says so at once when it is armed again.
                if core::mem::take(&mut single) {
                    break;
                }
                match link.read(tx.buffer(), &mut []) {
                    Ok(data) if tx.decode(data.bytes) => {
                        waiting = true;
                        single = tx.count() == 1;
                    }
                    Err(ReadError::Failed(Error::ShouldWait)) => break,
                    Err(ReadError::Failed(Error::PeerClosed)) => {
                        closed = true;
                        break;
                    }
                    _ => return 6,
                }
            }
            if closed {
                session = None;
                wake.renew();
            }
        }
        // With an interrupt, only for what is known to be left: a frame that
        // comes from here on holds the line, or fires the port.
        if waiting || (busy && !wake.seen) {
            continue;
        }
        if let Err(status) = wake.sleep(control, session.as_ref().unwrap_or(control)) {
            return status;
        }
    }
}
