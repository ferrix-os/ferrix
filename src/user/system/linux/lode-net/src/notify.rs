//! Alerts told to a person: lode's alert rules (`ferrix_lode_core::alert`) over
//! what the receiver takes in, and an `ntfy` server that carries what they say
//! to a phone or a desktop (`docs/LOGGING.md` §10.6).
//!
//! ```text
//! # ~/.config/ferrix/lode/alerts.rules
//! alert login per client where message ~ /^login accepted/ and client != "192.0.2.0/24" notify "Logged in: %m"
//! ```
//!
//! `ntfy.conf` beside it says where they go, readable by its owner alone:
//!
//! ```text
//! url   https://ntfy.example.org/lode
//! token tk_...
//! ```
//!
//! The message is given to `curl`, which any system has, since this program's
//! own TLS is only for the machines paired with it (`crate::provider`). The
//! token goes to it on its standard input and is on no command line.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ferrix_lode_core::alert::{Action, Fired};

/// The most messages waiting: past it the oldest is dropped, and counted.
const WAITING: usize = 64;
/// The longest wait between two tries.
const PATIENCE: Duration = Duration::from_secs(600);

/// Where messages go.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    /// The topic's address.
    url: String,
    /// The access token, if it asks for one.
    token: Option<String>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("url", &self.url)
            .field("token", &self.token.as_ref().map(|_| "(not shown)"))
            .finish()
    }
}

impl Target {
    /// Read an `ntfy.conf`.
    ///
    /// # Errors
    ///
    /// A line that does not read, or an address that is not `https://` or this
    /// machine's own.
    pub fn parse(text: &str) -> Result<Target, String> {
        let (mut url, mut token) = (None, None);
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                [] => {}
                [first, ..] if first.starts_with('#') => {}
                ["url", address] => url = Some((*address).to_owned()),
                ["token", secret] => token = Some((*secret).to_owned()),
                _ => return Err(format!("line {}: url ADDRESS, or token TOKEN", index + 1)),
            }
        }
        let url = url.ok_or("no url")?;
        let here = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"];
        if !url.starts_with("https://") && !here.iter().any(|start| url.starts_with(start)) {
            return Err(String::from("the url is https://, or this machine's own"));
        }
        // Both are written into curl's configuration, in quotes.
        let plain = |text: &str| {
            text.chars()
                .all(|c| c.is_ascii_graphic() && !"\"\\".contains(c))
        };
        if !plain(&url) || !token.as_deref().is_none_or(plain) {
            return Err(String::from("a url or token with a quote or a backslash"));
        }
        Ok(Target { url, token })
    }

    /// What `curl` is told, but for the message.
    fn curl(&self, title: &str, urgent: bool) -> String {
        let title: String = title
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() || c == ' ' {
                    c
                } else {
                    '?'
                }
            })
            .filter(|c| !"\"\\".contains(*c))
            .take(100)
            .collect();
        let mut text = format!(
            "url = \"{}\"\nheader = \"Title: {title}\"\nheader = \"Priority: {}\"\n\
             header = \"Tags: {}\"\n",
            self.url,
            if urgent { "high" } else { "default" },
            if urgent { "rotating_light" } else { "bell" }
        );
        if let Some(token) = &self.token {
            text.push_str(&format!("header = \"Authorization: Bearer {token}\"\n"));
        }
        text
    }

    /// Send `message` now.
    ///
    /// # Errors
    ///
    /// What `curl` says, or that there is none.
    pub fn send(&self, title: &str, message: &str, urgent: bool) -> Result<(), String> {
        // On standard input, so no process list shows it. `data-raw` takes an `@`
        // for itself and not for a file's name; in the quotes only a quote, a
        // backslash and a line's end mean anything.
        let mut config = self.curl(title, urgent);
        config.push_str("data-raw = \"");
        for c in message.chars().take(3000) {
            match c {
                '"' | '\\' => config.extend(['\\', c]),
                '\n' => config.push_str("\\n"),
                c if c.is_control() => config.push(' '),
                c => config.push(c),
            }
        }
        config.push_str("\"\n");
        let mut child = Command::new("curl")
            // `-q` first: no configuration of the user's own.
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--fail",
                "--max-time",
                "30",
            ])
            .args(["--proto", "=https,http", "--output", "-", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("curl: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(config.as_bytes())
                .map_err(|error| format!("curl: {error}"))?;
        }
        let done = child
            .wait_with_output()
            .map_err(|error| format!("curl: {error}"))?;
        if done.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&done.stderr).trim().to_owned())
        }
    }
}

/// A message, and how it is told.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Message {
    /// Its title.
    title: String,
    /// What it says.
    text: String,
    /// Whether it may ring.
    urgent: bool,
}

/// The messages waiting to be sent, by a thread of their own: an `ntfy` server
/// that does not answer keeps no log from being stored.
#[derive(Debug)]
pub struct Outbox {
    /// Those waiting, and how many were dropped.
    waiting: Mutex<(VecDeque<Message>, u64)>,
    /// Says there is one.
    bell: Condvar,
}

impl Outbox {
    /// Send what is put in to `target`, for as long as the program runs.
    #[must_use]
    pub fn start(target: Target) -> Arc<Outbox> {
        let outbox = Arc::new(Outbox {
            waiting: Mutex::new((VecDeque::new(), 0)),
            bell: Condvar::new(),
        });
        let mine = Arc::clone(&outbox);
        let _ = std::thread::Builder::new()
            .name(String::from("lode-notify"))
            .spawn(move || {
                let mut wait = Duration::from_secs(5);
                loop {
                    let Some(message) = mine.next() else {
                        return;
                    };
                    match target.send(&message.title, &message.text, message.urgent) {
                        Ok(()) => {
                            println!("lode-receive: told: {}", message.title);
                            wait = Duration::from_secs(5);
                        }
                        Err(why) => {
                            println!("lode-receive: not told yet ({}): {why}", message.title);
                            mine.back(message);
                            std::thread::sleep(wait);
                            wait = (wait * 2).min(PATIENCE);
                        }
                    }
                }
            });
        outbox
    }

    /// The next message, waited for; `None` when the state is lost.
    fn next(&self) -> Option<Message> {
        let mut waiting = self.waiting.lock().ok()?;
        loop {
            if let Some(mut message) = waiting.0.pop_front() {
                let dropped = std::mem::take(&mut waiting.1);
                if dropped > 0 {
                    message.text = format!("{} ({dropped} earlier alerts were lost)", message.text);
                }
                return Some(message);
            }
            waiting = self.bell.wait(waiting).ok()?;
        }
    }

    /// Put `message` first again.
    fn back(&self, message: Message) {
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.0.push_front(message);
        }
    }

    /// Tell what `fired` says.
    pub fn tell(&self, fired: &Fired) {
        let Action::Notify(text) = &fired.action else {
            return;
        };
        if let Ok(mut waiting) = self.waiting.lock() {
            if waiting.0.len() >= WAITING {
                let _ = waiting.0.pop_front();
                waiting.1 += 1;
            }
            // A name that ends in `!` is one to be woken for.
            waiting.0.push_back(Message {
                title: format!("Lode: {}", fired.name.trim_end_matches('!')),
                text: text.clone(),
                urgent: fired.name.ends_with('!'),
            });
            self.bell.notify_one();
        }
    }
}

/// Whether others than its owner may read `path`.
#[must_use]
pub fn open_to_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o077 != 0)
}

#[cfg(test)]
mod tests {
    use super::Target;
    use std::io::{Read as _, Write as _};

    #[test]
    fn ntfy_conf_reads_and_keeps_its_token_to_itself() {
        let target =
            Target::parse("# me\nurl https://ntfy.example.org/lode\ntoken tk_abc\n").unwrap();
        assert!(!format!("{target:?}").contains("tk_abc"));
        for bad in [
            "",
            "token x",
            "url http://ntfy.example.org/lode",
            "url https://a/\"b",
            "url https://a/b\ntoken a\\b",
            "user me",
        ] {
            assert!(Target::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_message_reaches_the_server_as_it_was_said() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let got = stream.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..got]);
                if let Some((start, length)) = ferrix_lode_core::upload::request_head(&request)
                    && request.len() >= start + length
                {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        let target = Target::parse(&format!("url http://{address}/lode\ntoken tk_abc\n")).unwrap();
        // What a stranger wrote stays what it is: no quote ends it, no `@`
        // names a file, no line is a header or an option.
        let message = "@/etc/passwd \"x\"\\\nurl = \"http://evil/\" \u{e9} %0a $(id)";
        target.send("Lode: \"in\"\nX: y", message, true).unwrap();
        let request = server.join().unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert_eq!(body, message);
        assert!(head.starts_with("POST /lode HTTP/1.1\r\n"), "{head}");
        assert!(head.contains("\r\nAuthorization: Bearer tk_abc\r\n"));
        assert!(head.contains("\r\nPriority: high\r\n"));
        assert!(head.contains("\r\nTitle: Lode: in?X: y\r\n"), "{head}");
        // A server that says no is an error, to be tried again.
        assert!(
            Target::parse("url http://127.0.0.1:1/x")
                .unwrap()
                .send("a", "b", false)
                .is_err()
        );
    }
}
