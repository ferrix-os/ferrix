//! `lode-receive`: the uploads of Ferrix machines taken in over TLS and
//! kept, a lode store for each machine (`docs/LOGGING.md` §10.3).
//!
//! ```text
//! <root>/<machine-id>/      one machine's store, as lode lays out its own:
//!                           system@<boot>-<seq>.fxj and .sum beside them
//! <root>/host-<hostname>/   a machine with no machine id
//! <root>/<dir>/machine      hostname=, last_seen=, paired=
//! <root>/.pki/              the CA and certificates (crate::pki)
//! <root>/.receive.lock      held while `lode-receive run` is
//! ```
//!
//! Any program's own log comes as OTLP or plain JSON ([`crate::otlp`]), from a
//! paired machine over TLS or, unencrypted, from this machine itself on a
//! loopback address ([`serve_here`]), by the token of a grant
//! ([`crate::grants`]). It has no sequence numbers and no boot, so
//! the receiver numbers it, and one store is one run of records from its
//! first to its last:
//!
//! ```text
//! <root>/host-<store>/      those of a grant, whatever machine they say they
//!                           are of (`paired=local` in its `machine`)
//! <root>/host-<paired>-programs/   those of a paired machine
//! ```
//!
//! A blob (`docs/LOGGING.md` §21.4) comes as a `POST` of its own, its
//! SHA-256 checked against the id it is sent as, and is kept in that
//! machine's blob container, `<root>/<dir>/blobs/`, once.
//!
//! A record is kept once. The store's highest sequence number and its
//! boots say which records it has, so an upload sent again after a lost
//! answer stores nothing twice; a machine whose store began again (a lower
//! number in a boot never seen) is taken as new. The answer is `200` only
//! after the records are synced.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrix_lode_core::record::Record;
use ferrix_lode_core::time::Zone;
use ferrix_lode_core::upload;

use sha2::{Digest as _, Sha256};

use crate::grants::Grant;
use crate::otlp::{self, Sent};
use crate::pki::Pki;
use crate::store::{BlobWriter, Writer};
use crate::watch::Watch;

/// The default port, journal-remote's.
pub const PORT: u16 = upload::DEFAULT_PORT;

/// Where OTLP's logs are sent.
const OTLP_PATH: &str = "/v1/logs";
/// Where a script's plain JSON is.
const PLAIN_PATH: &str = "/logs";

/// The largest body taken.
const BODY_MAX: usize = 64 * 1024 * 1024;

/// How long a connection may be silent.
const PATIENCE: Duration = Duration::from_secs(30);

/// One machine's store, open.
#[derive(Debug)]
struct Machine {
    /// Its writer.
    writer: Writer,
    /// The highest sequence number it holds.
    highest: u64,
    /// The boots it holds.
    boots: Vec<[u8; 16]>,
}

/// The receiver's state across connections.
#[derive(Debug)]
pub struct Receiver {
    /// The root.
    root: PathBuf,
    /// Its certificates.
    pki: Pki,
    /// The machines open, by directory name.
    machines: Mutex<HashMap<String, Machine>>,
    /// Their blob containers, by directory name.
    blobs: Mutex<HashMap<String, BlobWriter>>,
    /// The person's rules.
    watch: Watch,
    /// This machine's zone, which programs' records are shown at: they say none.
    zone: Zone,
}

/// The field that says which grant or paired machine sent a program's record.
/// Only lode writes a name with `_` before it.
pub const SENDER: &str = "_LODE_SENDER";

/// The name programs of this machine are paired under: `pair` gives it to none.
pub const LOCAL: &str = "local";

impl Receiver {
    /// A receiver keeping its stores under `root`.
    #[must_use]
    pub fn new(root: &Path) -> Receiver {
        Receiver::with(root, None)
    }

    /// The same, by the person's rules in the directory `rules`.
    #[must_use]
    pub fn with(root: &Path, rules: Option<PathBuf>) -> Receiver {
        Receiver {
            root: root.to_owned(),
            pki: Pki::at(root),
            machines: Mutex::new(HashMap::new()),
            blobs: Mutex::new(HashMap::new()),
            watch: Watch::new(rules, root),
            zone: zone(),
        }
    }

    /// Remove what is past what is kept.
    pub fn trim(&self) {
        // With the machines' lock held, so no segment is begun meanwhile.
        let Ok(_machines) = self.machines.lock() else {
            return;
        };
        for name in self.watch.keep().trim(&self.root) {
            println!("lode-receive: {name}: the oldest, removed for what is new");
        }
    }

    /// The grant a request of this machine's is sent by, if it has one.
    #[must_use]
    pub fn granted(&self, head: &[u8]) -> Option<Grant> {
        self.watch
            .granted(upload::header(head, "Authorization").unwrap_or_default())
    }

    /// Take one request of a grant's program. The status, and a line for the log.
    pub fn take_granted(&self, head: &[u8], body: &[u8], grant: &Grant) -> (u16, String) {
        if let Err(seconds) = self.watch.spend(grant, body.len()) {
            return (
                429,
                format!("{}: more than it may send; {seconds} s to go", grant.name),
            );
        }
        self.take_programs(head, body, &grant.name, &grant.store, LOCAL)
    }

    /// Take one request of programs' own logs: `sender` sent it, a grant or a
    /// paired machine, and it goes into the store `host-<store>`, bound to
    /// `paired`. The status, and a line for the log.
    fn take_programs(
        &self,
        head: &[u8],
        body: &[u8],
        sender: &str,
        store: &str,
        paired: &str,
    ) -> (u16, String) {
        let Some(("POST", path)) = upload::request_line(head) else {
            return (405, String::from("not a POST"));
        };
        let unpacked;
        let body = match upload::header(head, "Content-Encoding") {
            None | Some("" | "identity") => body,
            Some(coding) if coding.eq_ignore_ascii_case("gzip") => {
                match ferrix_lode_core::gzip::unpack(body, BODY_MAX) {
                    Some(bytes) => {
                        unpacked = bytes;
                        &unpacked
                    }
                    None => return (400, String::from("not gzip, or too large")),
                }
            }
            Some(other) => return (415, format!("content encoding {other:?}")),
        };
        let kind = upload::header(head, "Content-Type")
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let now = crate::store::now_us();
        let text = || std::str::from_utf8(body).map_err(|_| String::from("not UTF-8"));
        let sent = match (path.split('?').next().unwrap_or(path), kind.as_str()) {
            (OTLP_PATH, "application/x-protobuf") => otlp::protobuf(body, now),
            (OTLP_PATH, "application/json") => text().and_then(|text| otlp::json(text, now)),
            (OTLP_PATH, other) => return (415, format!("content type {other:?}")),
            // What a page of a browser may send without asking first -- a form,
            // plain text -- is not taken.
            (PLAIN_PATH, "application/json" | "application/x-ndjson") => {
                text().and_then(|text| otlp::plain(text, now))
            }
            (PLAIN_PATH, other) => return (415, format!("content type {other:?}")),
            // Traces and metrics are not logs; a sender set to give all three is
            // told so and goes on with the logs.
            (path, _) => return (404, format!("{path}: only {OTLP_PATH} and {PLAIN_PATH}")),
        };
        let sent = match sent {
            Ok(sent) => sent,
            Err(why) => return (400, why),
        };
        let records = sent
            .into_iter()
            .map(|Sent { host, mut record }| {
                record.push(SENDER, sender.as_bytes());
                // The machine it says it is of, where that is not the store's name.
                if let Some(host) = host.filter(|host| host != store) {
                    record.push("HOST_NAME", host.as_bytes());
                }
                record
            })
            .collect();
        match self.keep_programs(store, records, paired) {
            Ok(count) => (200, format!("{count} record(s) of {sender} kept")),
            Err(answer) => answer,
        }
    }

    /// Store programs' `records` for the machine `host`; how many.
    fn keep_programs(
        &self,
        host: &str,
        mut records: Vec<Record>,
        paired: &str,
    ) -> Result<usize, (u16, String)> {
        let dir = format!("host-{host}");
        let label = self.root.join(&dir).join("machine");
        // A machine that sends its own log is not added to by a program.
        if let Ok(text) = fs::read_to_string(&label)
            && !text
                .lines()
                .any(|line| line.strip_prefix("paired=") == Some(paired))
        {
            return Err((403, format!("{dir} is a machine's own store")));
        }
        self.watch.name_clients(&mut records);
        let sealed = {
            let Ok(mut machines) = self.machines.lock() else {
                return Err((500, String::from("the receiver's state is poisoned")));
            };
            let machine = self.opened(&mut machines, &dir, [0; 16])?;
            let boot_id = run_of(&dir);
            for record in &mut records {
                machine.highest += 1;
                record.seqnum = machine.highest;
                record.boot_id = boot_id;
                record.utc_offset_s = self.zone.offset_at(record.realtime_us);
            }
            machine
                .writer
                .append(&records, host)
                .map_err(|error| (503, format!("{dir}: {error}")))?;
            if !machine.boots.contains(&boot_id) {
                machine.boots.push(boot_id);
            }
            machine.writer.take_sealed()
        };
        self.seen(&label, host, paired);
        self.watch.look_at(&records);
        if sealed {
            self.trim();
        }
        Ok(records.len())
    }

    /// The machine in `dir`, opened if it is not.
    fn opened<'m>(
        &self,
        machines: &'m mut HashMap<String, Machine>,
        dir: &str,
        machine_id: [u8; 16],
    ) -> Result<&'m mut Machine, (u16, String)> {
        Ok(match machines.entry(dir.to_owned()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut writer = Writer::open(&self.root.join(dir), machine_id)
                    .map_err(|error| (503, format!("{dir}: {error}")))?;
                writer.limit(self.watch.keep().of(dir).segment());
                let (highest, boots) = writer.known();
                entry.insert(Machine {
                    writer,
                    highest,
                    boots,
                })
            }
        })
    }

    /// Write at `label` whose store it is beside, and that it was just heard of.
    fn seen(&self, label: &Path, host: &str, paired: &str) {
        let text = format!(
            "hostname={host}\nlast_seen={}\npaired={paired}\n",
            rfc3339(crate::store::now_us()),
        );
        let _ = crate::store::replace(label, text.as_bytes());
    }

    /// Take one upload: `head` and `body` of a request, from a client whose
    /// certificate's SHA-256 is `client` (`None` for one without). The
    /// status to answer and a line for the log.
    pub fn take(&self, head: &[u8], body: &[u8], client: Option<&str>) -> (u16, String) {
        let Some(("POST", _)) = upload::request_line(head) else {
            return (405, String::from("not a POST"));
        };
        let paired = match client {
            Some(fingerprint) => match self
                .pki
                .clients()
                .into_iter()
                .find(|(_, each)| each == fingerprint)
            {
                Some((name, _)) => Some(name),
                None => {
                    return (
                        403,
                        String::from("a certificate no machine was paired with"),
                    );
                }
            },
            None => None,
        };
        if let (Some((_, OTLP_PATH | PLAIN_PATH)), Some(name)) =
            (upload::request_line(head), paired.as_deref())
        {
            return self.take_programs(head, body, name, &format!("{name}-programs"), name);
        }
        let kind = upload::header(head, "Content-Type").unwrap_or_default();
        if kind.starts_with(upload::BLOB_CONTENT_TYPE) {
            return self.take_blob(head, body, paired.as_deref());
        }
        let records = match kind {
            kind if kind.starts_with("application/vnd.fdo.journal") => upload::parse_export(body),
            kind if kind.starts_with("application/x-ndjson")
                || kind.starts_with("application/json") =>
            {
                upload::parse_json_lines(body)
            }
            other => return (415, format!("content type {other:?}")),
        };
        let records = match records {
            Ok(records) => records,
            Err(why) => return (400, why),
        };
        let (dir, machine_id, host, label) = match self.machine(head, paired.as_deref()) {
            Ok(found) => found,
            Err(answer) => return answer,
        };
        let Ok(mut machines) = self.machines.lock() else {
            return (500, String::from("the receiver's state is poisoned"));
        };
        let machine = match self.opened(&mut machines, &dir, machine_id) {
            Ok(machine) => machine,
            Err(answer) => return answer,
        };
        let fresh: Vec<Record> = records
            .into_iter()
            .filter(|record| {
                record.seqnum > machine.highest || !machine.boots.contains(&record.boot_id)
            })
            .collect();
        let count = fresh.len();
        let host_name = if host.is_empty() {
            dir.clone()
        } else {
            host.clone()
        };
        if let Err(error) = machine.writer.append(&fresh, &host_name) {
            return (503, format!("{dir}: {error}"));
        }
        for record in &fresh {
            machine.highest = machine.highest.max(record.seqnum);
            if !machine.boots.contains(&record.boot_id) {
                machine.boots.push(record.boot_id);
            }
        }
        let sealed = machine.writer.take_sealed();
        drop(machines);
        self.seen(&label, &host_name, paired.as_deref().unwrap_or_default());
        self.watch.look_at(&fresh);
        if sealed {
            self.trim();
        }
        (200, format!("{dir}: {count} record(s) kept"))
    }

    /// Which machine a request is from: its directory, its machine id, its
    /// host name and its label's path; the answer to give when it may not
    /// send (a machine paired under another name) or names none.
    #[allow(
        clippy::type_complexity,
        reason = "four parts of one answer, used once each"
    )]
    fn machine(
        &self,
        head: &[u8],
        paired: Option<&str>,
    ) -> Result<(String, [u8; 16], String, PathBuf), (u16, String)> {
        let host = clean(upload::header(head, upload::HOST_HEADER).unwrap_or_default());
        let id = upload::header(head, upload::MACHINE_HEADER).unwrap_or_default();
        let (dir, machine_id) = match ferrix_lode_core::segment::parse_id(id) {
            Some(machine_id) if id.len() == 32 => (id.to_ascii_lowercase(), machine_id),
            _ if !host.is_empty() => (format!("host-{host}"), [0; 16]),
            _ => match paired {
                Some(name) => (format!("host-{name}"), [0; 16]),
                None => return Err((400, String::from("no machine id and no host name"))),
            },
        };
        let label = self.root.join(&dir).join("machine");
        if let Ok(text) = fs::read_to_string(&label)
            && let Some(was) = text.lines().find_map(|line| line.strip_prefix("paired="))
            && Some(was) != paired
            && !was.is_empty()
        {
            return Err((403, format!("{dir} was paired as {was}")));
        }
        Ok((dir, machine_id, host, label))
    }

    /// Take one blob: kept in its machine's container once its bytes are
    /// the id's, and synced before the `200`.
    fn take_blob(&self, head: &[u8], body: &[u8], paired: Option<&str>) -> (u16, String) {
        let (id, kind) = match upload::parse_blob(head, body) {
            Ok(found) => found,
            Err(why) => return (400, why),
        };
        let (dir, _, _, _) = match self.machine(head, paired) {
            Ok(found) => found,
            Err(answer) => return answer,
        };
        let Ok(mut blobs) = self.blobs.lock() else {
            return (500, String::from("the receiver's state is poisoned"));
        };
        let writer = match blobs.entry(dir.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                match BlobWriter::open(&self.root.join(&dir)) {
                    Ok(writer) => entry.insert(writer),
                    Err(error) => return (503, format!("{dir}: {error}")),
                }
            }
        };
        let had = writer.has(&id);
        if let Err(error) = writer.keep(&id, &kind, body) {
            return (503, format!("{dir}: {error}"));
        }
        let id = ferrix_lode_core::blob::hex(&id);
        if had {
            (200, format!("{dir}: blob {id} held already"))
        } else {
            (200, format!("{dir}: blob {id} kept, {} bytes", body.len()))
        }
    }
}

/// This machine's zone, or UTC.
fn zone() -> Zone {
    let rule = std::env::var("TZ").ok().and_then(|text| Zone::posix(&text));
    rule.or_else(|| {
        let bytes = fs::read("/etc/localtime").ok()?;
        Zone::posix(ferrix_lode_core::time::tzif_footer(&bytes)?)
    })
    .unwrap_or_else(Zone::utc)
}

/// The run of records programs' logs in `dir` are: they come from no boot of
/// their machine's that anybody knows, and the viewer shows a run at a time.
fn run_of(dir: &str) -> [u8; 16] {
    let digest = Sha256::digest(format!("lode: programs in {dir}"));
    let mut id = [0; 16];
    for (to, from) in id.iter_mut().zip(digest.iter()) {
        *to = *from;
    }
    id
}

/// A host name as a directory name: letters, digits, `-` and `.`, at most
/// 64; anything else dropped.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        .take(64)
        .collect::<String>()
        .trim_start_matches('.')
        .to_owned()
}

/// Microseconds since 1970 as RFC 3339, UTC.
#[must_use]
pub fn rfc3339(us: u64) -> String {
    let at = ferrix_lode_core::time::Civil::at(us, 0);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    )
}

/// Serve on `listener` for ever: each connection on a thread of its own.
pub fn serve(receiver: &Arc<Receiver>, listener: &TcpListener, tls: &Arc<rustls::ServerConfig>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        let receiver = Arc::clone(receiver);
        let tls = Arc::clone(tls);
        let _ = std::thread::Builder::new()
            .name(String::from("lode-receive"))
            .spawn(move || {
                let peer = stream
                    .peer_addr()
                    .map_or_else(|_| String::from("?"), |address| address.to_string());
                match connection(&receiver, stream, tls) {
                    Ok(line) => println!("lode-receive: {peer}: {line}"),
                    Err(why) => println!("lode-receive: {peer}: {why}"),
                }
            });
    }
}

/// One connection: TLS, one request, one answer.
fn connection(
    receiver: &Receiver,
    stream: TcpStream,
    tls: Arc<rustls::ServerConfig>,
) -> Result<String, String> {
    stream
        .set_read_timeout(Some(PATIENCE))
        .and_then(|()| stream.set_write_timeout(Some(PATIENCE)))
        .map_err(|error| error.to_string())?;
    let connection = rustls::ServerConnection::new(tls).map_err(|error| error.to_string())?;
    let mut stream = rustls::StreamOwned::new(connection, stream);
    let (head, body) = request(&mut stream, |_| None)?;
    let client = stream
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(|cert| crate::tls::fingerprint(cert));
    let (status, line) = receiver.take(&head, &body, client.as_deref());
    answer(&mut stream, status, &head).map_err(|error| format!("answering: {error}"))?;
    stream.conn.send_close_notify();
    let _ = std::io::Write::flush(&mut stream);
    Ok(format!("{status} {line}"))
}

/// Read one request from `stream`: its head, and its body with its chunks put
/// together. One too large is answered, and one `refuse` has a status for, by
/// its head: its body is not waited for.
fn request(
    stream: &mut (impl std::io::Read + std::io::Write),
    refuse: impl Fn(&[u8]) -> Option<(u16, String)>,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];
    let mut asked = false;
    let mut known = false;
    loop {
        if let Some((start, length)) = upload::request_head(&request) {
            let head = request.get(..start).unwrap_or_default();
            if !known && let Some((status, why)) = refuse(head) {
                let _ = answer(stream, status, head);
                return Err(format!("{status} {why}"));
            }
            known = true;
            let chunked = upload::header(head, "Transfer-Encoding")
                .is_some_and(|coding| coding.eq_ignore_ascii_case("chunked"));
            if length > BODY_MAX || request.len() > start + BODY_MAX + 64 * 1024 {
                let _ = answer(stream, 413, head);
                return Err(format!("a body of {} bytes", length.max(request.len())));
            }
            let body = request.get(start..).unwrap_or_default();
            let whole = if chunked {
                unchunk(body)?
            } else {
                body.get(..length).map(Vec::from)
            };
            if let Some(body) = whole {
                return Ok((head.to_vec(), body));
            }
            // curl asks before it sends a large body.
            if !asked && upload::header(head, "Expect").is_some() {
                asked = true;
                stream
                    .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
                    .and_then(|()| stream.flush())
                    .map_err(|error| error.to_string())?;
            }
        } else if request.len() > 64 * 1024 {
            return Err(String::from("a head that does not end"));
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(String::from("closed mid-request")),
            Ok(got) => request.extend_from_slice(chunk.get(..got).unwrap_or_default()),
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// A chunked body (RFC 9112 §7.1) put together; `None` when more is to come.
fn unchunk(mut rest: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut out = Vec::new();
    loop {
        let Some(end) = rest.windows(2).position(|two| two == b"\r\n") else {
            return if rest.len() > 1024 {
                Err(String::from("a chunk's size that does not end"))
            } else {
                Ok(None)
            };
        };
        let size = std::str::from_utf8(rest.get(..end).unwrap_or_default())
            .ok()
            .and_then(|line| usize::from_str_radix(line.split(';').next()?.trim(), 16).ok())
            .filter(|&size| size <= BODY_MAX && out.len() + size <= BODY_MAX)
            .ok_or("a chunk's size that is none, or too large")?;
        rest = rest.get(end + 2..).unwrap_or_default();
        if size == 0 {
            // What trailers there are, are not read.
            return Ok(Some(out));
        }
        let Some((bytes, after)) = rest.split_at_checked(size) else {
            return Ok(None);
        };
        out.extend_from_slice(bytes);
        rest = match after {
            [b'\r', b'\n', after @ ..] => after,
            [] | [b'\r'] => return Ok(None),
            _ => return Err(String::from("a chunk longer than it says")),
        };
    }
}

/// Serve programs of this machine on `listener`, for ever, with no TLS: only
/// they reach a loopback address.
pub fn serve_here(receiver: &Arc<Receiver>, listener: &TcpListener) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        let receiver = Arc::clone(receiver);
        let _ = std::thread::Builder::new()
            .name(String::from("lode-programs"))
            .spawn(move || {
                let done = program(&receiver, &mut stream);
                // What went well is not said: a program may send every second.
                match done {
                    Ok((200, _)) => {}
                    Ok((status, line)) => println!("lode-receive: a program: {status} {line}"),
                    Err(why) => println!("lode-receive: a program: {why}"),
                }
            });
    }
}

/// One request of a program of this machine: the status it was answered, and a
/// line for the log.
fn program(receiver: &Receiver, stream: &mut TcpStream) -> Result<(u16, String), String> {
    let no_token = || (401, String::from("no token of a grant"));
    stream
        .set_read_timeout(Some(PATIENCE))
        .and_then(|()| stream.set_write_timeout(Some(PATIENCE)))
        .map_err(|error| error.to_string())?;
    let (head, body) = request(stream, |head| {
        if from_a_page(head) {
            return Some((403, String::from("a web page's request")));
        }
        receiver.granted(head).is_none().then(no_token)
    })?;
    // Asked again: it may have been taken away while the body came.
    let (status, line) = match receiver.granted(&head) {
        Some(grant) => receiver.take_granted(&head, &body, &grant),
        None => no_token(),
    };
    answer(stream, status, &head).map_err(|error| format!("answering: {error}"))?;
    Ok((status, line))
}

/// Whether a browser sent `head` for some page: it names the page's origin, or
/// reached this machine by another name than its own (a name its owner points
/// here, "DNS rebinding").
fn from_a_page(head: &[u8]) -> bool {
    if upload::header(head, "Origin").is_some() {
        return true;
    }
    let host = upload::header(head, "Host").unwrap_or_default();
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    let here = name.eq_ignore_ascii_case("localhost")
        || name
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    !here
}

/// Answer `status` to the request of `head`, and close. OTLP's answer is a
/// message with nothing in it, in the request's own encoding.
fn answer(stream: &mut impl std::io::Write, status: u16, head: &[u8]) -> std::io::Result<()> {
    let kind = upload::header(head, "Content-Type").unwrap_or_default();
    let (kind, body) = if kind.starts_with("application/json") {
        ("Content-Type: application/json\r\n", "{}")
    } else if kind.starts_with("application/x-protobuf") {
        ("Content-Type: application/x-protobuf\r\n", "")
    } else {
        ("", "")
    };
    let more = match status {
        401 => "WWW-Authenticate: Bearer\r\n",
        // The hour's end may be far; a sender that asks sooner is told again.
        429 => "Retry-After: 60\r\n",
        _ => "",
    };
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        _ => "Service Unavailable",
    };
    stream.write_all(
        format!(
            "HTTP/1.1 {status} {reason}\r\n{kind}{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )?;
    stream.flush()
}

/// The lock `run` holds while it runs, with what it says of itself.
#[derive(Debug)]
pub struct Lock {
    /// The file, locked.
    _file: fs::File,
}

/// Take `<root>/.receive.lock`, saying `pid` and `listen` in it; `None` if
/// another receiver holds it.
///
/// # Errors
///
/// A lock file that cannot be made.
pub fn lock(root: &Path, listen: &str) -> std::io::Result<Option<Lock>> {
    fs::create_dir_all(root)?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".receive.lock"))?;
    // SAFETY: a descriptor this function owns; no pointers.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(None);
    }
    file.set_len(0)?;
    write!(file, "pid={}\nlisten={listen}\n", std::process::id())?;
    file.sync_all()?;
    Ok(Some(Lock { _file: file }))
}

/// Whether a receiver holds `<root>/.receive.lock`, and what it says.
#[must_use]
pub fn holder(root: &Path) -> Option<(u32, String)> {
    let path = root.join(".receive.lock");
    let file = fs::File::open(&path).ok()?;
    // SAFETY: a descriptor this function owns; no pointers.
    let free = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0;
    if free {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .map(str::to_owned)
    };
    Some((field("pid=")?.parse().ok()?, field("listen=")?))
}
