//! One owner per connection. Partial frames survive read timeouts.
use super::*;
use lode_net::tls;
use rustls::{ClientConnection, Connection, ServerConfig, ServerConnection, pki_types::ServerName};
use std::net::{SocketAddr, TcpStream};

pub(super) const ALPN: &[u8] = b"lode-live/1";
pub(super) fn pin(path: &str) -> Result<String> {
    let certs = tls::certificates(path.as_ref())?;
    let leaf = certs.first().ok_or("missing leaf")?;
    Ok(tls::fingerprint(leaf.as_ref()))
}

pub(super) struct Wire {
    conn: Connection,
    sock: TcpStream,
    frame: Frame,
    used: usize,
    born: Instant,
    partial: Option<Instant>,
    pub(super) peer: String,
}
impl Wire {
    pub(super) fn connect(args: &[String]) -> Result<Self> {
        let [addr, name, ca, cert, key, server, ..] = args else {
            return Err(USAGE.into());
        };
        let mut config = tls::client(ca.as_ref(), Some((cert.as_ref(), key.as_ref())))?;
        let c = Arc::get_mut(&mut config).ok_or("shared config")?;
        c.alpn_protocols = vec![ALPN.to_vec()];
        c.resumption = rustls::client::Resumption::disabled();
        let conn = ClientConnection::new(config, ServerName::try_from(name.clone())?)?;
        let sock = TcpStream::connect_timeout(&addr.parse::<SocketAddr>()?, sec(5))?;
        let w = Self::open(conn.into(), sock)?;
        if w.peer != pin(server)? {
            return Err("wrong server pin".into());
        }
        Ok(w)
    }
    pub(super) fn accept(config: Arc<ServerConfig>, sock: TcpStream) -> Result<Self> {
        Self::open(ServerConnection::new(config)?.into(), sock)
    }
    fn open(mut conn: Connection, sock: TcpStream) -> Result<Self> {
        sock.set_nodelay(true)?;
        sock.set_write_timeout(Some(sec(2)))?;
        sock.set_read_timeout(Some(sec(2)))?;
        conn.set_buffer_limit(Some(16384));
        let mut w = Self {
            conn,
            sock,
            frame: [0; 24],
            used: 0,
            born: Instant::now(),
            partial: None,
            peer: String::new(),
        };
        while w.conn.is_handshaking() {
            w.flush()?;
            if w.born.elapsed() > sec(6) {
                return Err("handshake timeout".into());
            }
            let _ = w.read_tls()?;
        }
        w.flush()?;
        if w.conn.alpn_protocol() != Some(ALPN) {
            return Err("live ALPN required".into());
        }
        let cert = w
            .conn
            .peer_certificates()
            .and_then(|c| c.first())
            .ok_or("peer certificate required")?;
        w.peer = tls::fingerprint(cert.as_ref());
        Ok(w)
    }
    fn flush(&mut self) -> Result<()> {
        let start = Instant::now();
        while self.conn.wants_write() {
            if start.elapsed() > sec(2) || self.conn.write_tls(&mut self.sock)? == 0 {
                return Err("write timeout".into());
            }
        }
        Ok(())
    }
    fn read_tls(&mut self) -> Result<bool> {
        match self.conn.read_tls(&mut self.sock) {
            Ok(0) => Err("disconnected".into()),
            Ok(_) => {
                let state = self.conn.process_new_packets()?;
                if state.peer_has_closed() {
                    return Err("closed".into());
                }
                self.flush()?;
                Ok(true)
            }
            Err(e) if timed(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    pub(super) fn send(&mut self, f: &Frame) -> Result<()> {
        self.conn.writer().write_all(f)?;
        self.flush()
    }
    pub(super) fn recv(&mut self, timeout: Duration) -> Result<Option<Frame>> {
        if self.born.elapsed() > sec(3600) || self.partial.is_some_and(|t| t.elapsed() > sec(5)) {
            return Err("session or frame deadline".into());
        }
        let mut tried = false;
        loop {
            match self.conn.reader().read(&mut self.frame[self.used..]) {
                Ok(0) => return Err("eof".into()),
                Ok(n) => {
                    self.used += n;
                    if self.used == 24 {
                        self.used = 0;
                        self.partial = None;
                        return Ok(Some(self.frame));
                    }
                    let _ = self.partial.get_or_insert_with(Instant::now);
                }
                Err(e) if timed(&e) => {
                    if tried {
                        return Ok(None);
                    }
                    self.sock.set_read_timeout(Some(timeout))?;
                    if !self.read_tls()? {
                        return Ok(None);
                    }
                    tried = true;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}
