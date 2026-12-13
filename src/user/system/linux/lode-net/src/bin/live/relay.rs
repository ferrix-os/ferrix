//! One tenant per listener. Never hold the registry lock across I/O.
use super::*;
use lode_net::tls;
use std::{
    net::TcpListener,
    sync::{
        Mutex, MutexGuard,
        mpsc::{SyncSender, sync_channel},
    },
    thread,
};

struct View {
    id: u64,
    filter: Demand,
    expires: Instant,
    tx: SyncSender<Frame>,
}
#[derive(Default)]
struct State {
    guest: Option<(u64, u8, bool)>,
    views: Vec<View>,
}
type Hub = Arc<Mutex<State>>;
fn lock(h: &Hub) -> MutexGuard<'_, State> {
    h.lock().unwrap_or_else(|e| e.into_inner())
}
impl State {
    fn current(&mut self, now: Instant) -> (Demand, u8) {
        self.views.retain(|v| v.expires >= now + sec(4));
        let mut levels = OFF;
        let mut ttl = 60;
        for v in &self.views {
            for (dst, src) in levels.iter_mut().zip(v.filter) {
                *dst = (*dst).max(src);
            }
            ttl = ttl.min(v.expires.duration_since(now).as_secs() as u8);
        }
        (levels, ttl)
    }
    fn deliver(&mut self, f: Frame, now: Instant) {
        self.views
            .retain(|v| v.expires > now && (!accepts(&v.filter, &f) || v.tx.try_send(f).is_ok()));
    }
    fn remove(&mut self, id: u64) {
        if self.guest.is_some_and(|g| g.0 == id) {
            self.guest = None;
            self.views.clear();
        }
        self.views.retain(|v| v.id != id);
    }
}
struct Session {
    hub: Hub,
    id: u64,
    peer: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        lock(&self.hub).remove(self.id);
        eprintln!("live end {} {}", self.id, self.peer);
    }
}
fn first(w: &mut Wire) -> Result<Frame> {
    let start = Instant::now();
    while start.elapsed() < sec(5) {
        if let Some(f) = w.recv(TICK)? {
            return Ok(f);
        }
    }
    Err("registration timeout".into())
}
fn guest(
    w: &mut Wire,
    s: &Session,
    web_only: bool,
    registry: Option<&std::path::Path>,
) -> Result<()> {
    let hello = first(w)?;
    let ceiling = hello[1];
    // A BIOS guest has only Ferrgate web events. Zero retains the
    // original multi-source agent protocol.
    let mut bios = agent::hello(6);
    bios[2] = 1 << 4;
    if (web_only && hello != bios)
        || (!web_only && (!matches!(ceiling, 6 | 7) || hello != agent::hello(ceiling)))
    {
        return Err("bad agent".into());
    }
    {
        let mut h = lock(&s.hub);
        if h.guest.is_some() {
            return Err("already connected".into());
        }
        h.guest = Some((s.id, ceiling, web_only));
    }
    let mut check = Instant::now();
    let mut last = Instant::now();
    let mut next = last;
    let mut sent = OFF;
    let mut window = last;
    let mut count = 0;
    loop {
        let now = Instant::now();
        if let Some(dir) = registry
            && now >= check
        {
            if tls::fingerprint(&authority::current(dir)?) != w.peer {
                return Err("superseded".into());
            }
            check = now + sec(1);
        }
        if last.elapsed() > sec(65) {
            return Err("agent timeout".into());
        }
        let (levels, ttl) = lock(&s.hub).current(now);
        if levels != sent || next <= now {
            if ttl == 0 {
                return Err("viewer expiring".into());
            }
            w.send(&demand(levels, ttl))?;
            sent = levels;
            // Refresh before the shortest contributing lease. A near-expiry
            // viewer must not take down unrelated active streams.
            next = now
                + sec(if levels == OFF {
                    45
                } else {
                    (u64::from(ttl) / 2).min(20)
                });
        }
        if let Some(f) = w.recv(TICK)? {
            last = Instant::now();
            if window.elapsed() >= sec(1) {
                window = last;
                count = 0;
            }
            count += 1;
            if count > 160 {
                return Err("agent rate".into());
            }
            if f == PING {
                continue;
            }
            if (web_only && f[1] != 4) || !accepts(&[ceiling; 7], &f) {
                return Err("bad event".into());
            }
            // In-flight records after an unsubscribe never regain their audience.
            lock(&s.hub).deliver(f, last);
        }
    }
}
fn viewer(w: &mut Wire, s: &Session, limit: u8) -> Result<()> {
    let request = first(w)?;
    let (filter, ttl) = decode(&request)?;
    if ttl != 0
        || filter.iter().filter(|&&v| v != 0).count() != 1
        || filter.iter().any(|&v| v > limit)
    {
        return Err("scope denied".into());
    }
    let (tx, rx) = sync_channel(128);
    let start = Instant::now();
    let end = start + sec(if filter.contains(&7) { 300 } else { 3500 });
    {
        let mut h = lock(&s.hub);
        let (_, ceiling, web_only) = h.guest.ok_or("agent offline")?;
        if (web_only && filter[4] != 6)
            || filter.iter().any(|&l| l > ceiling)
            || h.views.len() >= 12
        {
            return Err("unavailable".into());
        }
        h.views.push(View {
            id: s.id,
            filter,
            expires: (start + sec(60)).min(end),
            tx,
        });
    }
    eprintln!("live subscribe {} {} {filter:?}", s.id, s.peer);
    let mut renewed = start;
    let mut ping = start;
    loop {
        let now = Instant::now();
        if now >= end
            || renewed.elapsed() >= sec(60)
            || !lock(&s.hub).views.iter().any(|v| v.id == s.id)
        {
            return Err("subscription ended".into());
        }
        if now >= ping {
            w.send(&PING)?;
            ping = now + sec(20);
        }
        for _ in 0..32 {
            let Ok(f) = rx.try_recv() else { break };
            if Instant::now() >= end || renewed.elapsed() >= sec(60) {
                return Err("expired".into());
            }
            w.send(&f)?;
        }
        if let Some(f) = w.recv(TICK)? {
            if f != request || renewed.elapsed() < sec(10) {
                return Err("bad renewal".into());
            }
            renewed = Instant::now();
            let mut h = lock(&s.hub);
            let v = h
                .views
                .iter_mut()
                .find(|v| v.id == s.id && v.expires > renewed)
                .ok_or("expired")?;
            v.expires = (renewed + sec(60)).min(end);
        }
    }
}
pub(super) fn serve(args: &[String], bios: bool) -> Result<()> {
    let [addr, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    run_listener(TcpListener::bind(addr)?, rest, usize::MAX, bios, false)
}
#[cfg(test)]
pub(super) fn listen(listener: TcpListener, args: &[String], limit: usize) -> Result<()> {
    run_listener(listener, args, limit, false, false)
}
pub(super) fn automatic(args: &[String]) -> Result<()> {
    let [addr, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    run_listener(TcpListener::bind(addr)?, rest, usize::MAX, true, true)
}
fn route(
    registry: &Option<std::path::PathBuf>,
    enrollment: Option<Arc<rustls::ServerConfig>>,
    params: Option<[String; 4]>,
    sock: &std::net::TcpStream,
    config: &mut Arc<rustls::ServerConfig>,
    pins: &mut [String; 3],
) -> Result<bool> {
    if let (Some(dir), Some(enroll), Some([ca, cert, key, viewer])) = (registry, enrollment, params)
    {
        sock.set_read_timeout(Some(sec(2)))?;
        let mut tag = [0];
        if sock.peek(&mut tag)? == 1 && tag[0] == b'F' {
            authority::enroll(dir, sock.try_clone()?, enroll)?;
            return Ok(false);
        }
        if let Ok(leaf) = authority::current(dir) {
            (*config, pins[0]) = bios::pinned(&ca, &cert, &key, leaf.into(), &viewer, true)?;
            let c = Arc::get_mut(config).ok_or("shared config")?;
            c.alpn_protocols = vec![wire::ALPN.to_vec()];
            c.send_tls13_tickets = 0;
            c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        }
    }
    Ok(true)
}
fn run_listener(
    listener: TcpListener,
    args: &[String],
    limit: usize,
    bios: bool,
    auto: bool,
) -> Result<()> {
    let [ca, server, key, guest_cert, view_cert, extra @ ..] = args else {
        return Err(USAGE.into());
    };
    if extra.len() > 1 || (bios && !extra.is_empty()) {
        return Err(USAGE.into());
    }
    let registry = auto.then(|| std::path::PathBuf::from(guest_cert));
    let enrollment = if auto {
        Some(authority::config(server, key)?)
    } else {
        None
    };
    let (mut config, guest_pin) = if auto {
        (
            tls::server(server.as_ref(), key.as_ref(), ca.as_ref(), false)?,
            String::from("no device"),
        )
    } else if bios {
        bios::server(ca, server, key, guest_cert, view_cert)?
    } else {
        (
            tls::server(server.as_ref(), key.as_ref(), ca.as_ref(), false)?,
            wire::pin(guest_cert)?,
        )
    };
    let pins = [
        guest_pin,
        wire::pin(view_cert)?,
        extra
            .first()
            .map(|s| wire::pin(s))
            .transpose()?
            .unwrap_or_default(),
    ];
    let server_pin = wire::pin(server)?;
    for (i, p) in pins.iter().enumerate() {
        if p == &server_pin || pins[..i].contains(p) {
            return Err("overlapping roles".into());
        }
    }

    let c = Arc::get_mut(&mut config).ok_or("shared config")?;
    c.alpn_protocols = vec![wire::ALPN.to_vec()];
    c.send_tls13_tickets = 0;
    c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    let hub = Hub::default();
    for (id, sock) in listener.incoming().take(limit).enumerate() {
        let Ok(sock) = sock else {
            thread::sleep(TICK);
            continue;
        };
        if Arc::strong_count(&hub) > 16 {
            continue;
        }
        let hub = hub.clone();
        let mut config = config.clone();
        let mut pins = pins.clone();
        let registry = registry.clone();
        let enrollment = enrollment.clone();
        let params = auto.then(|| [ca.clone(), server.clone(), key.clone(), view_cert.clone()]);
        if thread::Builder::new()
            .spawn(move || {
                let result = (|| -> Result<()> {
                    if !route(&registry, enrollment, params, &sock, &mut config, &mut pins)? {
                        return Ok(());
                    }
                    let mut w = Wire::accept(config, sock)?;
                    let s = Session {
                        hub,
                        id: id as u64,
                        peer: w.peer.clone(),
                    };
                    match pins.iter().position(|p| p == &w.peer) {
                        Some(0) => guest(&mut w, &s, bios, registry.as_deref()),
                        Some(1) => viewer(&mut w, &s, 6),
                        Some(2) => viewer(&mut w, &s, 7),
                        _ => Err("unauthorized peer".into()),
                    }
                })();
                if let Err(e) = result {
                    eprintln!("live connection {id}: {e}");
                }
            })
            .is_err()
        {
            thread::sleep(TICK);
        }
    }
    Ok(())
}

#[test]
fn expiry_and_backpressure_are_per_view() {
    let now = Instant::now();
    let mut state = State::default();
    let (a, _a) = sync_channel(1);
    let (b, rx) = sync_channel(8);
    let mut filter = OFF;
    filter[0] = 6;
    state.views.push(View {
        id: 1,
        filter,
        expires: now + sec(55),
        tx: b,
    });
    filter[0] = 7;
    state.views.push(View {
        id: 2,
        filter,
        expires: now + sec(9),
        tx: a,
    });
    assert_eq!(state.current(now).1, 9);
    let mut event = PING;
    event[0] = 1;
    event[2] = 7;
    state.deliver(event, now);
    state.deliver(event, now);
    assert!(rx.try_recv().is_err());
    assert_eq!(state.current(now).0[0], 6);
    assert_eq!(state.current(now + sec(61)).0, OFF);
}
