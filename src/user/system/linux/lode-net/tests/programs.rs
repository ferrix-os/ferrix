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
    let port = start(&root, None);
    let with =
        |more: &[&str]| -> (String, String) { curl(port, "/logs", &[&JSON[..], more].concat()) };
    let line =
        r#"{"message":"backup done","level":"warn","service":"backup","host":"box","size":7}"#;
    assert_eq!(with(&["-d", line]), ("200".into(), "{}".into()));
    let otlp = r#"{"resourceLogs":[{"resource":{"attributes":[{"key":"host.name","value":{"stringValue":"box"}}]},
        "scopeLogs":[{"scope":{"name":"app"},"logRecords":[{"severityNumber":17,"body":{"stringValue":"no disk"}}]}]}]}"#;
    assert_eq!(
        curl(port, "/v1/logs", &[&JSON[..], &["-d", otlp]].concat()),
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
    let port = start(&root, None);
    assert_eq!(
        curl(port, "/logs", &[&JSON[..], &["-d", line]].concat()).0,
        "200"
    );
    let again = stored(&root, "host-box");
    assert_eq!((again.len(), again[4].seqnum), (5, 5));
    assert_eq!(again[4].boot_id, records[0].boot_id);

    let refused = |more: &[&str], path: &str| curl(port, path, more).0;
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
    // A machine that sends its own log is not added to, and no name leaves the
    // root.
    std::fs::create_dir_all(root.join("host-real")).unwrap();
    std::fs::write(
        root.join("host-real/machine"),
        "hostname=real\npaired=real\n",
    )
    .unwrap();
    assert_eq!(
        refused(
            &["-H", json, "-d", r#"{"message":"x","host":"real"}"#],
            "/logs"
        ),
        "403"
    );
    assert_eq!(
        refused(
            &["-H", json, "-d", r#"{"message":"x","host":"../../up"}"#],
            "/logs"
        ),
        "200"
    );
    assert!(!root.parent().unwrap().join("up").exists());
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
    let port = start(&root, Some(rules));
    let say = |message: &str, more: &str| {
        let line = format!(r#"{{"message":"{message}","service":"sshdt","host":"demo"{more}}}"#);
        assert_eq!(
            curl(port, "/logs", &[&JSON[..], &["-d", &line]].concat()).0,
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
