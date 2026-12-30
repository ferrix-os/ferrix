//! Programs' own logs, end to end: sent with curl as anybody would, kept in
//! their machine's store, refused from a web page, and told of by an alert.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use ferrix_lode_core::record::Record;
use lode_net::grants::{self, Grants, LIMIT};
use lode_net::receive::{self, Receiver};
use lode_net::store;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A receiver of this machine's programs, its port.
fn start(root: &Path, rules: Option<PathBuf>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let receiver = Arc::new(Receiver::with(root, rules));
    let _ = std::thread::spawn(move || receive::serve_here(&receiver, &listener));
    port
}

/// A grant for each of `stores` in the directory `rules`: the header with its
/// token.
fn granted(rules: &Path, stores: &[&str], limit: u64) -> Vec<String> {
    let mut grants = Grants::default();
    let tokens = stores
        .iter()
        .map(|store| grants.add(store, store, limit, "2026-12-30").unwrap())
        .map(|token| format!("Authorization: Bearer {token}"))
        .collect();
    grants::write(rules, &grants).unwrap();
    tokens
}

/// What curl was answered: the status, and the body.
fn curl(port: u16, path: &str, args: &[&str]) -> (String, String) {
    let done = Command::new("curl")
        .args(["-q", "-s", "-m", "10", "-w", "\n%{http_code}"])
        .args(args)
        .arg(format!("http://127.0.0.1:{port}{path}"))
        .output()
        .unwrap();
    let text = String::from_utf8(done.stdout).unwrap();
    let (body, status) = text.rsplit_once('\n').unwrap();
    (status.to_owned(), body.to_owned())
}

fn stored(root: &Path, dir: &str) -> Vec<Record> {
    store::segments(&[root.join(dir)])
        .iter()
        .flat_map(store::Segment::records)
        .collect()
}

const JSON: [&str; 2] = ["-H", "Content-Type: application/json"];

#[test]
fn what_a_program_sends_is_kept_and_what_a_page_sends_is_not() {
    let root = scratch("programs");
    let rules = root.join(".rules");
    let token = granted(&rules, &["box"], LIMIT).remove(0);
    let sent = |port: u16, path: &str, args: &[&str]| {
        curl(port, path, &[&["-H", token.as_str()], args].concat())
    };
    let port = start(&root, Some(rules.clone()));
    let with =
        |more: &[&str]| -> (String, String) { sent(port, "/logs", &[&JSON[..], more].concat()) };
    let line =
        r#"{"message":"backup done","level":"warn","service":"backup","host":"box","size":7}"#;
    assert_eq!(with(&["-d", line]), ("200".into(), "{}".into()));
    let otlp = r#"{"resourceLogs":[{"resource":{"attributes":[{"key":"host.name","value":{"stringValue":"box"}}]},
        "scopeLogs":[{"scope":{"name":"app"},"logRecords":[{"severityNumber":17,"body":{"stringValue":"no disk"}}]}]}]}"#;
    assert_eq!(
        sent(port, "/v1/logs", &[&JSON[..], &["-d", otlp]].concat()),
        ("200".into(), "{}".into())
    );
    // In chunks, and packed, as OpenTelemetry's collector sends.
    let chunked = ["-H", "Transfer-Encoding: chunked", "-d", line];
    assert_eq!(with(&chunked).0, "200");
    let file = root.join(".body.gz");
    let packed = Command::new("sh")
        .args(["-c", "printf %s \"$1\" | gzip -c > \"$2\"", "sh", line])
        .arg(&file)
        .status()
        .unwrap();
    assert!(packed.success());
    let data = format!("@{}", file.display());
    let gzip = ["-H", "Content-Encoding: gzip", "--data-binary", &data];
    assert_eq!(with(&gzip).0, "200");
    let records = stored(&root, "host-box");
    let said: Vec<(&str, u8, u64)> = records
        .iter()
        .map(|r| (r.get_str("MESSAGE").unwrap(), r.priority, r.seqnum))
        .collect();
    assert_eq!(
        said,
        [
            ("backup done", 4, 1),
            ("no disk", 3, 2),
            ("backup done", 4, 3),
            ("backup done", 4, 4)
        ]
    );
    assert!(records.iter().all(|r| r.boot_id == records[0].boot_id));
    assert_eq!(records[0].get_str("SIZE"), Some("7"));
    // A receiver started again goes on from there, in the same run.
    let port = start(&root, Some(rules));
    assert_eq!(
        sent(port, "/logs", &[&JSON[..], &["-d", line]].concat()).0,
        "200"
    );
    let again = stored(&root, "host-box");
    assert_eq!((again.len(), again[4].seqnum), (5, 5));
    assert_eq!(again[4].boot_id, records[0].boot_id);

    let refused = |more: &[&str], path: &str| sent(port, path, more).0;
    let json = JSON[1];
    // A page's script has its origin on it; a form and a plain text need no
    // asking of a browser's; a name pointed here is not this machine's.
    assert_eq!(
        refused(
            &["-H", json, "-H", "Origin: https://evil.example", "-d", line],
            "/logs"
        ),
        "403"
    );
    assert_eq!(
        refused(&["-H", "Content-Type: text/plain", "-d", line], "/logs"),
        "415"
    );
    assert_eq!(refused(&["-d", line], "/logs"), "415");
    assert_eq!(
        refused(
            &["-H", json, "-H", "Host: evil.example:4318", "-d", line],
            "/logs"
        ),
        "403"
    );
    assert_eq!(
        refused(
            &["-H", json, "-H", "Host: localhost:4318", "-d", line],
            "/logs"
        ),
        "200"
    );
    assert_eq!(refused(&["-X", "OPTIONS"], "/logs"), "405");
    assert_eq!(refused(&["-H", json, "-d", "{}"], "/v1/traces"), "404");
    assert_eq!(refused(&["-H", json, "-d", "nonsense"], "/logs"), "400");
}

#[test]
fn a_program_writes_its_own_store_by_its_token_and_no_other() {
    let root = scratch("grants");
    let rules = root.join(".rules");
    let tokens = granted(&rules, &["shop", "demo"], LIMIT);
    let port = start(&root, Some(rules.clone()));
    let line = r#"{"message":"x","host":"demo","_lode_sender":"demo","sender":"demo"}"#;
    let send = |headers: &[&str]| -> String {
        let mut args = vec!["-H", JSON[1], "-d", line];
        for header in headers {
            args.extend(["-H", header]);
        }
        curl(port, "/logs", &args).0
    };
    // No token, one that is none, one cut short, one as another scheme's.
    assert_eq!(send(&[]), "401");
    assert_eq!(send(&["Authorization: Bearer lode_0"]), "401");
    assert_eq!(send(&[&tokens[0][..tokens[0].len() - 1]]), "401");
    assert_eq!(send(&[&tokens[0].replace("Bearer", "Basic")]), "401");
    assert!(!root.join("host-shop").exists() && !root.join("host-demo").exists());
    // Whatever it says it is, it is the shop.
    assert_eq!(send(&[&tokens[0]]), "200");
    assert_eq!(stored(&root, "host-demo").len(), 0);
    let records = stored(&root, "host-shop");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].get_str(receive::SENDER), Some("shop"));
    let senders = records[0]
        .fields
        .iter()
        .filter(|field| field.name == receive::SENDER)
        .count();
    assert_eq!(senders, 1);
    assert_eq!(records[0].get_str("LODE_SENDER"), Some("demo"));
    assert_eq!(records[0].get_str("HOST_NAME"), Some("demo"));
    // Taken away, it is out at once; the other is not.
    let mut grants = grants::read(&rules).unwrap();
    assert!(grants.remove("shop"));
    grants::write(&rules, &grants).unwrap();
    assert_eq!(send(&[&tokens[0]]), "401");
    assert_eq!(send(&[&tokens[1]]), "200");
    // A grant into a machine's own store writes nothing there.
    std::fs::create_dir_all(root.join("host-real")).unwrap();
    std::fs::write(
        root.join("host-real/machine"),
        "hostname=real\npaired=real\n",
    )
    .unwrap();
    let real = granted(&rules, &["real"], LIMIT).remove(0);
    assert_eq!(send(&[&real]), "403");
    // The file open to others lets nobody in, and so does one that does not read.
    let path = rules.join(grants::FILE);
    let mode = |mode: u32| {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(&path, mode).unwrap();
    };
    let demo = granted(&rules, &["demo"], LIMIT).remove(0);
    assert_eq!(send(&[&demo]), "200");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}nonsense\n")).unwrap();
    assert_eq!(send(&[&demo]), "401");
    std::fs::write(&path, &text).unwrap();
    assert_eq!(send(&[&demo]), "200");
    std::fs::write(&path, format!("{text}\n")).unwrap();
    mode(0o644);
    assert_eq!(send(&[&demo]), "401");
}

#[test]
fn a_program_that_sends_too_much_is_told_to_wait_and_a_large_one_unasked_is_not_read() {
    let root = scratch("limit");
    let rules = root.join(".rules");
    let token = granted(&rules, &["loud"], 100).remove(0);
    let port = start(&root, Some(rules));
    let send = || {
        let line = r#"{"message":"0123456789012345678901234567890123456789"}"#;
        curl(
            port,
            "/logs",
            &["-H", &token, "-H", JSON[1], "-d", line, "-D", "-"],
        )
    };
    assert_eq!(send().0, "200");
    let (status, head) = send();
    assert_eq!(status, "429");
    assert!(head.contains("\r\nRetry-After: 60\r\n"), "{head}");
    assert_eq!(stored(&root, "host-loud").len(), 1);
    // With no token, 60 MB are announced and none waited for.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .write_all(b"POST /logs HTTP/1.1\r\nHost: localhost\r\nContent-Length: 60000000\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 401 Unauthorized\r\n"),
        "{answer}"
    );
    assert!(
        answer.contains("\r\nWWW-Authenticate: Bearer\r\n"),
        "{answer}"
    );
}

/// A stand-in for an ntfy server: each message it is sent.
fn ntfy() -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (send, receive) = mpsc::channel();
    let _ = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            while let Ok(got) = stream.read(&mut chunk) {
                request.extend_from_slice(&chunk[..got]);
                let whole = ferrix_lode_core::upload::request_head(&request)
                    .is_some_and(|(start, length)| request.len() >= start + length);
                if whole || got == 0 {
                    break;
                }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            let _ = send.send(String::from_utf8_lossy(&request).into_owned());
        }
    });
    (port, receive)
}

#[test]
fn an_alert_tells_once_for_each_network_and_not_of_history() {
    let root = scratch("alerts");
    let rules = root.join(".rules");
    std::fs::create_dir_all(&rules).unwrap();
    let (server, told) = ntfy();
    let conf = rules.join("ntfy.conf");
    std::fs::write(
        &conf,
        format!("url http://127.0.0.1:{server}/lode\ntoken tk_x\n"),
    )
    .unwrap();
    // Before anything reads it, others may not.
    let mut mode = std::fs::metadata(&conf).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o600);
    std::fs::set_permissions(&conf, mode).unwrap();
    std::fs::write(
        rules.join("alerts.rules"),
        "alert login! per client where message ~ /^login accepted/ and client != \"198.51.100.0/24\" notify \"%s (%m)\"\n",
    )
    .unwrap();
    // The table of networks, as the viewer fetches it.
    let table = "192.0.2.0\t192.0.2.255\t64500\tDE\tEX Example Net\n";
    let packed = Command::new("sh")
        .args(["-c", "printf %s \"$1\" | gzip -c > \"$2\"", "sh", table])
        .arg(root.join(lode_net::watch::NETS))
        .status()
        .unwrap();
    assert!(packed.success());
    let token = granted(&rules, &["demo"], LIMIT).remove(0);
    let port = start(&root, Some(rules));
    let say = |message: &str, more: &str| {
        let line = format!(r#"{{"message":"{message}","service":"sshdt","host":"demo"{more}}}"#);
        assert_eq!(
            curl(
                port,
                "/logs",
                &[&JSON[..], &["-H", &token, "-d", &line]].concat()
            )
            .0,
            "200"
        );
    };
    say("login refused peer=192.0.2.9:1", "");
    say(
        "login accepted peer=192.0.2.9:1 old",
        r#","time":"2020-01-01T00:00:00Z""#,
    );
    say("login accepted peer=198.51.100.3:1 mine", "");
    say("login accepted peer=192.0.2.9:1 one", "");
    say("login accepted peer=192.0.2.10:1 same network", "");
    say("login accepted peer=203.0.113.3:1 two", "");
    let wait = Duration::from_secs(10);
    let first = told.recv_timeout(wait).unwrap();
    assert!(
        first.contains("\r\nPriority: high\r\n") && first.contains("\r\nTitle: Lode: login\r\n"),
        "{first}"
    );
    assert!(
        first.ends_with("192.0.2.0/24 (login accepted peer=192.0.2.9:1 one)"),
        "{first}"
    );
    let second = told.recv_timeout(wait).unwrap();
    assert!(
        second.ends_with("203.0.113.0/24 (login accepted peer=203.0.113.3:1 two)"),
        "{second}"
    );
    assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
    // Whose the network was is on the record for good.
    let records = stored(&root, "host-demo");
    assert_eq!(records[0].get_str("CLIENT"), Some("192.0.2.0/24"));
    assert_eq!(records[0].get_str("CLIENT_OWNER"), Some("Example Net"));
    assert_eq!(records[5].get_str("CLIENT_COUNTRY"), None);
    // The label is not: a rule may change.
    assert_eq!(records[0].get_str("LABEL"), None);
}
