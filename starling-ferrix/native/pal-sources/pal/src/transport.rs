//! One native receiver per attached Ferrix transport. Kernel waits stay
//! off the executor. A bounded queue applies backpressure to the reader.
use ferrix_rt::{
    Kernel,
    native::{Deadline, Object, Signals, channel::Channel},
};
use std::{io, net::SocketAddrV4, sync::Arc, time::Duration};
use tokio::sync::mpsc;
pub enum Event {
    Connected(u32, [u8; 4]),
    Closed(u32),
    Stream(u32, Vec<u8>),
    Datagram(SocketAddrV4, Vec<u8>),
}
fn decode(b: &[u8]) -> Option<Event> {
    let id = u32::from_le_bytes(b.get(1..5)?.try_into().ok()?);
    Some(match b[0] {
        0 => Event::Closed(id),
        1 => Event::Stream(id, b[5..].to_vec()),
        2 => Event::Connected(id, b[5..].try_into().ok()?),
        4 if (7..=1479).contains(&b.len()) => Event::Datagram(
            SocketAddrV4::new(
                std::net::Ipv4Addr::new(b[3], b[4], b[5], b[6]),
                u16::from_be_bytes([b[1], b[2]]),
            ),
            b[7..].to_vec(),
        ),
        _ => return None,
    })
}
pub struct Transport {
    link: Arc<Channel<Kernel>>,
    rx: mpsc::Receiver<Event>,
}
impl Transport {
    pub fn attach(link: Channel<Kernel>) -> io::Result<Self> {
        let link = Arc::new(link);
        let reader = link.clone();
        let (tx, rx) = mpsc::channel(32);
        std::thread::Builder::new().spawn(move || {
            let mut b = [0; 4096];
            while !tx.is_closed() {
                let deadline = Deadline::At(super::fx_clock(0).saturating_add(100_000_000));
                let Ok(signals) =
                    reader.wait_one(Signals::READABLE | Signals::PEER_CLOSED, deadline)
                else {
                    continue;
                };
                if !signals.intersects(Signals::READABLE) {
                    if signals.intersects(Signals::PEER_CLOSED) {
                        break;
                    }
                    continue;
                }
                let Ok(m) = reader.read(&mut b, &mut []) else {
                    break;
                };
                if let Some(event) = decode(&b[..m.bytes]) {
                    if tx.blocking_send(event).is_err() {
                        break;
                    }
                }
            }
        })?;
        Ok(Self { link, rx })
    }
    pub async fn next(&mut self) -> Option<Event> {
        self.rx.recv().await
    }
    pub async fn send(&self, event: &Event) -> io::Result<()> {
        let mut b = Vec::new();
        match event {
            Event::Stream(id, data) if data.len() <= 1500 => {
                b.push(1);
                b.extend(id.to_le_bytes());
                b.extend(data)
            }
            Event::Datagram(peer, data) if (1..=1472).contains(&data.len()) => {
                b.push(4);
                b.extend(peer.port().to_be_bytes());
                b.extend(peer.ip().octets());
                b.extend(data)
            }
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        for _ in 0..10 {
            match self.link.write(&b) {
                Ok(_) => return Ok(()),
                Err(ferrix_rt::native::Error::ShouldWait) => {
                    tokio::time::sleep(Duration::from_millis(1)).await
                }
                Err(_) => return Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
        Err(io::ErrorKind::WouldBlock.into())
    }
}
