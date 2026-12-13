//! Guest worker. No journal, control socket or incoming network connection.
use super::*;
use std::os::unix::net::UnixStream;
pub(super) fn hello(ceiling: u8) -> Frame {
    let mut f = PING;
    f[0] = 3;
    f[1] = ceiling;
    f
}
fn connect(args: &[String]) -> Result<()> {
    use std::os::fd::AsRawFd;
    let tap = UnixStream::connect("/run/lode-live/events")?;
    let mut peer = libc::ucred {
        pid: 0,
        uid: !0,
        gid: !0,
    };
    let size = libc::socklen_t::try_from(size_of_val(&peer))?;
    let mut len = size;
    // SAFETY: tap owns the open socket and peer and len are live writable
    // objects with exactly the sizes getsockopt receives.
    let rc = unsafe {
        libc::getsockopt(
            tap.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::from_mut(&mut peer).cast(),
            &mut len,
        )
    };
    if rc != 0 || len != size || peer.uid != 0 {
        return Err("untrusted live socket".into());
    }
    session(Wire::connect(args)?, tap)
}
pub(super) fn session(mut w: Wire, mut tap: UnixStream) -> Result<()> {
    tap.set_read_timeout(Some(sec(2)))?;
    tap.set_write_timeout(Some(sec(1)))?;
    let mut cap = [0];
    tap.read_exact(&mut cap)?;
    if !matches!(cap[0], 6 | 7) {
        return Err("bad tap".into());
    }
    w.send(&hello(cap[0]))?;
    tap.set_nonblocking(true)?;
    let mut until = Instant::now() + sec(6);
    let mut filter = OFF;
    let mut record = [0; 24];
    let mut used = 0;
    let mut updates = 0;
    let mut window = Instant::now();
    let mut events = 0;
    loop {
        let now = Instant::now();
        if now >= until {
            return Err("lease expired".into());
        }
        let wait = if filter == OFF {
            until - now
        } else {
            TICK.min(until - now)
        };
        let incoming = w.recv(wait)?;
        if Instant::now() >= until {
            return Err("lease expired".into());
        }
        if window.elapsed() >= sec(1) {
            window = Instant::now();
            updates = 0;
            events = 0;
        }
        if let Some(f) = incoming {
            updates += 1;
            let (d, ttl) = decode(&f)?;
            if updates > 12 || ttl == 0 || d.iter().any(|&v| v > cap[0]) {
                return Err("policy refused".into());
            }
            until = Instant::now() + sec(u64::from(ttl));
            if d != OFF || filter != OFF {
                tap.write_all(&f[1..9])?;
            }
            filter = d;
            w.send(&PING)?;
        }
        for _ in 0..64 {
            match tap.read(&mut record[used..]) {
                Ok(0) => return Err("tap closed".into()),
                Ok(n) => used += n,
                Err(e) if timed(&e) => break,
                Err(e) => return Err(e.into()),
            }
            if used == 24 {
                used = 0;
                if Instant::now() >= until {
                    return Err("lease expired".into());
                }
                if !accepts(&filter, &record) {
                    continue;
                }
                events += 1;
                if events > 128 {
                    return Err("tap rate exceeded".into());
                }
                w.send(&record)?;
            }
        }
    }
}
pub(super) fn run(args: &[String]) -> Result<()> {
    let mut backoff = 1;
    loop {
        let start = Instant::now();
        if let Err(e) = connect(args) {
            eprintln!("live reconnect: {e}");
        }
        if start.elapsed() > sec(60) {
            backoff = 1;
        }
        let mut jitter = [0; 2];
        lode_net::random::fill(&mut jitter)?;
        std::thread::sleep(
            sec(backoff) + Duration::from_millis(u64::from(u16::from_be_bytes(jitter)) % 1000),
        );
        backoff = (backoff * 2).min(60);
    }
}
