//! Loopback integration, ephemeral CA, real TLS, no production material.
use super::*;
use lode_net::pki::{Pki, expired_client_for_tests};
use std::{net::TcpListener, os::unix::net::UnixStream, thread};
#[test]
fn projection_is_closed_and_scope_is_strict() {
    use ferrix_lode_core::{live::project, record::Record};
    let mut r = Record::new(7, 42, 1);
    r.push("MESSAGE", b"wake key 123 secret");
    r.push("SYSLOG_FACILITY", b"3");
    r.push("FERRIX_SUBSYSTEM", b"net");
    assert!(project(&r).is_none());
    r.push("_TRANSPORT", b"console");
    r.push("_KERNEL_SEQNUM", b"1");
    let mut f = PING;
    f[0] = 1;
    f[2] = 7;
    f[3] = 1;
    f[23] = 42;
    assert_eq!(project(&r), Some(f));
    assert!(!accepts(&[6; 7], &f));
    f[1] = 255;
    assert!(!accepts(&[7; 7], &f));
    for i in 0..24 {
        let mut bad = demand(OFF, 1);
        bad[i] = 255;
        assert!(decode(&bad).is_err());
    }
    let mut d = OFF;
    d[3] = 7;
    assert!(decode(&demand(d, 60)).is_err());
}
fn take(w: &mut Wire) -> Result<Frame> {
    let now = Instant::now();
    while now.elapsed() < sec(3) {
        if let Some(f) = w.recv(TICK)? {
            return Ok(f);
        }
    }
    Err("deadline".into())
}
#[test]
fn live_roles_fanout_and_cancellation() -> Result<()> {
    let mut nonce = [0; 12];
    lode_net::random::fill(&mut nonce)?;
    let root = std::env::temp_dir().join(format!("lode-live-{nonce:x?}"));
    std::fs::create_dir(&root)?;
    let p = Pki::at(&root);
    for name in ["guest", "observer", "diagnostic", "stranger"] {
        let _ = p.pair(name, &["localhost".to_string()])?;
    }
    let _ = expired_client_for_tests(&root)?;
    let (cert, key) = p.server();
    let strings = |paths: Vec<std::path::PathBuf>| {
        paths
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    let args = strings(vec![
        p.ca(),
        cert.clone(),
        key,
        p.client("guest").0,
        p.client("observer").0,
        p.client("diagnostic").0,
    ]);
    let bind = || TcpListener::bind("127.0.0.1:0");
    let l = bind()?;
    let addr = l.local_addr()?.to_string();
    let mut duplicate = args.clone();
    duplicate[5] = duplicate[4].clone();
    assert!(relay::listen(bind()?, &duplicate, 0).is_err());
    let server = thread::spawn(move || relay::listen(l, &args, 9).is_ok());
    let client = |name: &str| {
        let (c, k) = p.client(name);
        let mut a = vec![addr.clone(), "localhost".to_string()];
        a.extend(strings(vec![p.ca(), c, k, cert.clone()]));
        a
    };
    let guest = Wire::connect(&client("guest"))?;
    let (mut local, worker) = UnixStream::pair()?;
    local.set_read_timeout(Some(sec(4)))?;
    local.write_all(&[7])?;
    let agent = thread::spawn(move || agent::session(guest, worker).is_err());
    let info = demand([6, 0, 0, 0, 0, 0, 0], 0);
    let debug = demand([7, 0, 0, 0, 0, 0, 0], 0);
    let mut v = Wire::connect(&client("observer"))?;
    v.send(&info)?;
    assert_eq!(take(&mut v)?, PING);
    let mut buf = [0; 8];
    local.read_exact(&mut buf)?;
    assert_eq!(buf[0], 6);
    // A valid viewer identity without live ALPN and an anonymous client
    // requesting the correct protocol must both fail before a subscription.
    for anonymous in [false, true] {
        let (c, k) = p.client("observer");
        let mut cfg = lode_net::tls::client(&p.ca(), (!anonymous).then_some((&c, &k)))?;
        if anonymous {
            Arc::get_mut(&mut cfg)
                .ok_or("shared config")?
                .alpn_protocols = vec![wire::ALPN.to_vec()];
        }
        let mut conn = rustls::ClientConnection::new(cfg, "localhost".try_into()?)?;
        let mut sock = std::net::TcpStream::connect(&addr)?;
        sock.set_read_timeout(Some(sec(3)))?;
        let mut stream = rustls::Stream::new(&mut conn, &mut sock);
        let mut reply = PING;
        let result = stream
            .write_all(&demand([6, 0, 0, 0, 0, 0, 0], 0))
            .and_then(|()| stream.read_exact(&mut reply));
        assert!(result.is_err_and(|e| !timed(&e)));
    }
    for (name, request) in [("stranger", info), ("observer", debug), ("expired", info)] {
        let r = (|| {
            let mut w = Wire::connect(&client(name))?;
            w.send(&request)?;
            take(&mut w)
        })();
        assert!(r.is_err());
    }
    let mut wrong = client("observer");
    wrong[5] = wrong[3].clone();
    assert!(Wire::connect(&wrong).is_err());
    let mut diag = Wire::connect(&client("diagnostic"))?;
    diag.send(&debug)?;
    assert_eq!(take(&mut diag)?, PING);
    local.read_exact(&mut buf)?;
    assert_eq!(buf[0], 7);
    let mut event = PING;
    event[0] = 1;
    event[2] = 7;
    local.write_all(&event)?;
    assert_eq!(take(&mut diag)?, event);
    event[2] = 6;
    local.write_all(&event)?;
    assert_eq!(take(&mut v)?, event);
    assert_eq!(take(&mut diag)?, event);
    drop(diag);
    local.read_exact(&mut buf)?;
    assert_eq!(buf[0], 6);
    drop(v);
    local.read_exact(&mut buf)?;
    assert_eq!(&buf[..7], &OFF);
    drop(local);
    assert!(server.join().is_ok_and(|ok| ok));
    // Guest sleeps on the network when idle. Its session ends at the next heartbeat.
    drop(agent);
    std::fs::remove_dir_all(root)?;
    Ok(())
}
