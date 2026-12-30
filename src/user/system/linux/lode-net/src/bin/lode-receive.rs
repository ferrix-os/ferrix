//! `lode-receive`: Ferrix machines' logs, kept on a Linux host
//! (`docs/LOGGING.md` §10.3). An ordinary user's program.
//!
//! ```text
//! lode-receive pair --machine NAME --server-name HOST [--server-name HOST]... [--port P] [--root DIR] [--json]
//! lode-receive run [--listen ADDR:PORT] [--local ADDR:PORT] [--root DIR] [--rules DIR] [--allow-unpaired]
//! lode-receive check [--root DIR] [--json]
//! lode-receive install-service [--listen ADDR:PORT] [--local ADDR:PORT] [--root DIR] [--json]
//! lode-receive grant NAME [--store STORE] [--limit SIZE] [--rules DIR] [--json]
//!                                                   let a program send here: its token, said once
//! lode-receive grants [--rules DIR] [--json]        the programs that may
//! lode-receive revoke NAME [--rules DIR]            let it no more, from now on
//! lode-receive tell [--rules DIR] TEXT             TEXT sent where alerts go, to try it
//! lode-receive show --machine DIR [--root DIR]     a machine's records, journald's JSON a line
//! ```
//!
//! `--local` takes this machine's own programs' logs, as OpenTelemetry's OTLP or
//! plain JSON (`lode_net::otlp`): 127.0.0.1:4318 is where they send it unless
//! told otherwise. Each needs the token of a grant; its records go into the store
//! of its name, or `--store`, at most `--limit` of them (64M) within an hour.
//! `--rules` is where grants.conf, keep.conf, labels.rules, alerts.rules and
//! ntfy.conf are (`lode_net::watch`): ~/.config/ferrix/lode.
//!
//! Exit status: 0 done; 1 an error running; 2 usage; 3 `check` found no
//! receiver running; 4 certificate or key trouble.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use lode_net::grants;
use lode_net::pki::Pki;
use lode_net::receive::{self, Receiver};

/// What went wrong, and the status it ends with.
struct Failure(u8, String);

/// The options every subcommand reads.
#[derive(Default)]
struct Options {
    /// `--root`.
    root: Option<PathBuf>,
    /// `--json`.
    json: bool,
    /// `--machine`.
    machine: Option<String>,
    /// `--server-name`, each.
    servers: Vec<String>,
    /// `--port`.
    port: Option<u16>,
    /// `--listen`.
    listen: Option<String>,
    /// `--allow-unpaired`.
    unpaired: bool,
    /// `--local`.
    local: Option<std::net::SocketAddr>,
    /// `--rules`.
    rules: Option<PathBuf>,
    /// `--store`.
    store: Option<String>,
    /// `--limit`.
    limit: Option<u64>,
    /// The words that are no option.
    words: Vec<String>,
}

/// The subcommands, for whoever names none.
const COMMANDS: &str = "pair, run, check, show, grant, grants, revoke, tell or install-service";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|arg| arg == "--json");
    let result = match args.split_first() {
        Some((command, rest)) => parse(rest).and_then(|options| match command.as_str() {
            "pair" => pair(&options),
            "run" => run(&options),
            "check" => check(&options),
            "install-service" => install(&options),
            "show" => show(&options),
            "tell" => tell(&options),
            "grant" => grant(&options),
            "grants" => list_grants(&options),
            "revoke" => revoke(&options),
            other => Err(Failure(2, format!("{other}: {COMMANDS}"))),
        }),
        None => Err(Failure(2, String::from(COMMANDS))),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(Failure(code, why)) => {
            if json {
                println!("{{\"error\":{}}}", quoted(&why));
            } else {
                eprintln!("lode-receive: {why}");
            }
            ExitCode::from(code)
        }
    }
}

/// Read the options after the subcommand.
fn parse(args: &[String]) -> Result<Options, Failure> {
    let mut options = Options::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = |name: &str| {
            words
                .next()
                .cloned()
                .ok_or_else(|| Failure(2, format!("{name} needs a value")))
        };
        match word.as_str() {
            "--root" => options.root = Some(PathBuf::from(value("--root")?)),
            "--json" => options.json = true,
            "--machine" => options.machine = Some(value("--machine")?),
            "--server-name" => options.servers.push(value("--server-name")?),
            "--port" => {
                let port = value("--port")?;
                options.port = Some(
                    port.parse()
                        .ok()
                        .filter(|&port| port != 0)
                        .ok_or_else(|| Failure(2, format!("{port}: not a port")))?,
                );
            }
            "--listen" => options.listen = Some(value("--listen")?),
            "--allow-unpaired" => options.unpaired = true,
            "--local" => {
                let address = value("--local")?;
                options.local = Some(
                    address
                        .parse()
                        .ok()
                        .filter(|address: &std::net::SocketAddr| address.ip().is_loopback())
                        .ok_or_else(|| {
                            Failure(
                                2,
                                format!(
                                    "{address}: not a loopback address and a port, as \
                                     127.0.0.1:4318: what comes there is not encrypted"
                                ),
                            )
                        })?,
                );
            }
            "--store" => options.store = Some(value("--store")?),
            "--limit" => {
                let size = value("--limit")?;
                options.limit = Some(
                    ferrix_lode_core::retention::size_bytes(&size)
                        .filter(|&size| size > 0)
                        .ok_or_else(|| Failure(2, format!("{size}: not a size, as 64M")))?,
                );
            }
            "--rules" => options.rules = Some(PathBuf::from(value("--rules")?)),
            text if !text.starts_with('-') => options.words.push(text.to_owned()),
            other => return Err(Failure(2, format!("{other}: not an option"))),
        }
    }
    Ok(options)
}

/// `--root`, or `~/.local/share/ferrix/lode-receive`.
fn root(options: &Options) -> Result<PathBuf, Failure> {
    if let Some(root) = &options.root {
        return Ok(root.clone());
    }
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))
        .ok_or_else(|| {
            Failure(
                1,
                String::from("no HOME to keep the stores under; give --root"),
            )
        })?;
    Ok(home.join("ferrix/lode-receive"))
}

/// `--rules`, or `~/.config/ferrix/lode`.
fn rules(options: &Options) -> Option<PathBuf> {
    options.rules.clone().or_else(|| {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
            .map(|config| config.join("ferrix/lode"))
    })
}

/// `--listen`, or every address on `--port` (19532).
fn listen(options: &Options) -> String {
    options
        .listen
        .clone()
        .unwrap_or_else(|| format!("0.0.0.0:{}", options.port.unwrap_or(receive::PORT)))
}

/// `pair`.
fn pair(options: &Options) -> Result<u8, Failure> {
    let name = options
        .machine
        .as_deref()
        .filter(|name| *name != receive::LOCAL)
        .ok_or_else(|| {
            Failure(
                2,
                String::from(
                    "pair needs --machine NAME, and not `local`: this machine's programs are",
                ),
            )
        })?;
    let root = root(options)?;
    let port = options.port.unwrap_or(receive::PORT);
    let paired = Pki::at(&root)
        .pair(name, &options.servers)
        .map_err(|why| Failure(4, why))?;
    let remote_dir = format!("/etc/ferrix/lode-upload.d/{name}");
    let server = options.servers.first().cloned().unwrap_or_default();
    let line = format!(
        "{name} https://{server}:{port}/upload export ca={remote_dir}/ca.pem \
         cert={remote_dir}/client.pem key={remote_dir}/client.key"
    );
    let files = [
        (&paired.ca, format!("{remote_dir}/ca.pem"), "0644"),
        (
            &paired.client_cert,
            format!("{remote_dir}/client.pem"),
            "0644",
        ),
        (
            &paired.client_key,
            format!("{remote_dir}/client.key"),
            "0600",
        ),
    ];
    if options.json {
        let files: Vec<String> = files
            .iter()
            .map(|(local, remote, mode)| {
                format!(
                    "{{\"local\":{},\"remote\":{},\"mode\":{}}}",
                    quoted(&local.display().to_string()),
                    quoted(remote),
                    quoted(mode)
                )
            })
            .collect();
        println!(
            "{{\"machine\":{},\"listen\":{},\"ca_fingerprint\":{},\"server_fingerprint\":{},\
             \"remote_files\":[{}],\"remote_config_file\":\"/etc/ferrix/lode-upload.conf\",\
             \"remote_config_line\":{},\"remote_restart\":\"svc enable lode-upload.service && svc restart lode-upload.service\"}}",
            quoted(name),
            quoted(&format!("0.0.0.0:{port}")),
            quoted(&paired.ca_fingerprint),
            quoted(&paired.server_fingerprint),
            files.join(","),
            quoted(&line)
        );
    } else {
        println!(
            "paired {name}; server certificate {}",
            paired.server_fingerprint
        );
        println!("copy to the machine, as root:");
        for (local, remote, mode) in &files {
            println!("  {} -> {remote} (mode {mode})", local.display());
        }
        println!("and put this line in its /etc/ferrix/lode-upload.conf:");
        println!("  {line}");
        println!("then: svc enable lode-upload.service && svc restart lode-upload.service");
    }
    Ok(0)
}

/// `run`.
fn run(options: &Options) -> Result<u8, Failure> {
    let root = root(options)?;
    let listen = listen(options);
    let pki = Pki::at(&root);
    let (cert, key) = pki.server();
    // With no machine paired there is no certificate, and nobody to take logs
    // from but this machine's own programs.
    let tls = if options.local.is_some() && !cert.exists() {
        None
    } else {
        Some(
            lode_net::tls::server(&cert, &key, &pki.ca(), options.unpaired)
                .map_err(|why| Failure(4, format!("{why} (run `lode-receive pair` first)")))?,
        )
    };
    let Some(_lock) =
        receive::lock(&root, &listen).map_err(|error| Failure(1, error.to_string()))?
    else {
        return Err(Failure(
            1,
            format!("another lode-receive keeps {}", root.display()),
        ));
    };
    let bind = |address: &str| {
        std::net::TcpListener::bind(address)
            .map_err(|error| Failure(1, format!("{address}: {error}")))
    };
    let receiver = Arc::new(Receiver::with(&root, rules(options)));
    receiver.trim();
    let here = options
        .local
        .map(|address| bind(&address.to_string()))
        .transpose()?;
    let Some(tls) = tls else {
        if let (Some(here), Some(address)) = (here, options.local) {
            println!(
                "lode-receive: this machine's programs on http://{address}, keeping {}",
                root.display()
            );
            receive::serve_here(&receiver, &here);
        }
        return Ok(1);
    };
    let listener = bind(&listen)?;
    println!(
        "lode-receive: on {listen}{}, keeping {}{}",
        options.local.map_or_else(String::new, |address| format!(
            ", this machine's programs on http://{address}"
        )),
        root.display(),
        if options.unpaired {
            ", unpaired machines taken"
        } else {
            ""
        }
    );
    if let Some(here) = here {
        let receiver = Arc::clone(&receiver);
        let _ = std::thread::spawn(move || receive::serve_here(&receiver, &here));
    }
    receive::serve(&receiver, &listener, &tls);
    Ok(1)
}

/// The rules' directory, or why there is none.
fn rules_dir(options: &Options) -> Result<PathBuf, Failure> {
    rules(options).ok_or_else(|| Failure(1, String::from("no HOME; give --rules")))
}

/// `grant`: a token for a program, said once.
fn grant(options: &Options) -> Result<u8, Failure> {
    let [name] = options.words.as_slice() else {
        return Err(Failure(2, String::from("grant NAME")));
    };
    let dir = rules_dir(options)?;
    let mut grants = grants::read(&dir).map_err(|why| Failure(1, why))?;
    let store = options.store.as_deref().unwrap_or(name);
    let today = receive::rfc3339(lode_net::store::now_us());
    let day = today.split('T').next().unwrap_or_default();
    let token = grants
        .add(name, store, options.limit.unwrap_or(grants::LIMIT), day)
        .map_err(|why| Failure(2, why))?;
    grants::write(&dir, &grants).map_err(|why| Failure(1, why))?;
    if options.json {
        println!(
            "{{\"name\":{},\"store\":{},\"token\":{}}}",
            quoted(name),
            quoted(store),
            quoted(&token)
        );
    } else {
        println!(
            "{name} may send now, into host-{store}. Its token, which is not said again:\n\n  {token}\n\n\
             A program with OpenTelemetry:\n\n  \
             OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318\n  \
             OTEL_EXPORTER_OTLP_HEADERS=\"Authorization=Bearer%20{token}\"\n\n\
             A script:\n\n  curl -H \"Authorization: Bearer $TOKEN\" -H 'Content-Type: application/json' \\\n       \
             -d '{{\"message\":\"it works\"}}' http://127.0.0.1:4318/logs"
        );
    }
    Ok(0)
}

/// `grants`: who may send.
fn list_grants(options: &Options) -> Result<u8, Failure> {
    let grants = grants::read(&rules_dir(options)?).map_err(|why| Failure(1, why))?;
    if options.json {
        let list: Vec<String> = grants
            .all()
            .iter()
            .map(|each| {
                format!(
                    "{{\"name\":{},\"store\":{},\"limit\":{},\"made\":{}}}",
                    quoted(&each.name),
                    quoted(&each.store),
                    each.limit,
                    quoted(&each.made)
                )
            })
            .collect();
        println!("[{}]", list.join(","));
        return Ok(0);
    }
    if grants.all().is_empty() {
        println!("no program may send; `lode-receive grant NAME` lets one");
    }
    for each in grants.all() {
        println!(
            "{}  into host-{}  {} MiB an hour  since {}",
            each.name,
            each.store,
            each.limit >> 20,
            each.made
        );
    }
    Ok(0)
}

/// `revoke`: a program may send no more.
fn revoke(options: &Options) -> Result<u8, Failure> {
    let [name] = options.words.as_slice() else {
        return Err(Failure(2, String::from("revoke NAME")));
    };
    let dir = rules_dir(options)?;
    let mut grants = grants::read(&dir).map_err(|why| Failure(1, why))?;
    if !grants.remove(name) {
        return Err(Failure(1, format!("{name} has no grant")));
    }
    grants::write(&dir, &grants).map_err(|why| Failure(1, why))?;
    println!("{name} may send no more; what it sent is kept");
    Ok(0)
}

/// `tell`: a message sent where alerts go, now.
fn tell(options: &Options) -> Result<u8, Failure> {
    let path = rules(options)
        .ok_or_else(|| Failure(1, String::from("no HOME for ntfy.conf; give --rules")))?
        .join("ntfy.conf");
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Failure(1, format!("{}: {error}", path.display())))?;
    let target = lode_net::notify::Target::parse(&text)
        .map_err(|why| Failure(1, format!("{}: {why}", path.display())))?;
    if options.words.is_empty() {
        return Err(Failure(2, String::from("tell TEXT")));
    }
    target
        .send("Lode", &options.words.join(" "), false)
        .map_err(|why| Failure(1, why))?;
    println!("sent");
    Ok(0)
}

/// `check`.
fn check(options: &Options) -> Result<u8, Failure> {
    let root = root(options)?;
    let held = receive::holder(&root);
    let (cert, _) = Pki::at(&root).server();
    let fingerprint = lode_net::tls::certificates(&cert)
        .ok()
        .and_then(|certs| certs.first().map(|cert| lode_net::tls::fingerprint(cert)));
    let mut machines = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let Ok(dir) = entry.file_name().into_string() else {
                continue;
            };
            if dir.starts_with('.') || !entry.path().is_dir() {
                continue;
            }
            let label = std::fs::read_to_string(entry.path().join("machine")).unwrap_or_default();
            let field = |name: &str| {
                label
                    .lines()
                    .find_map(|line| line.strip_prefix(name))
                    .map(str::to_owned)
            };
            let records: usize = lode_net::store::segments(&[entry.path()])
                .iter()
                .map(|segment| {
                    segment.summary().map_or_else(
                        || segment.records().len(),
                        |summary| usize::try_from(summary.records).unwrap_or(0),
                    )
                })
                .sum();
            machines.push((dir, field("hostname="), field("last_seen="), records));
        }
    }
    machines.sort();
    if options.json {
        let list: Vec<String> = machines
            .iter()
            .map(|(dir, host, seen, records)| {
                format!(
                    "{{\"dir\":{},\"hostname\":{},\"last_seen\":{},\"records\":{records}}}",
                    quoted(dir),
                    host.as_deref().map_or_else(|| String::from("null"), quoted),
                    seen.as_deref().map_or_else(|| String::from("null"), quoted)
                )
            })
            .collect();
        println!(
            "{{\"running\":{},\"pid\":{},\"listen\":{},\"server_fingerprint\":{},\"machines\":[{}]}}",
            held.is_some(),
            held.as_ref()
                .map_or_else(|| String::from("null"), |(pid, _)| pid.to_string()),
            held.as_ref()
                .map_or_else(|| String::from("null"), |(_, listen)| quoted(listen)),
            fingerprint
                .as_deref()
                .map_or_else(|| String::from("null"), quoted),
            list.join(",")
        );
    } else {
        match &held {
            Some((pid, listen)) => println!("running: pid {pid} on {listen}"),
            None => println!("not running"),
        }
        if let Some(fingerprint) = &fingerprint {
            println!("server certificate: {fingerprint}");
        }
        for (dir, host, seen, records) in &machines {
            println!(
                "{dir}  {}  {records} record(s), last seen {}",
                host.as_deref().unwrap_or("?"),
                seen.as_deref().unwrap_or("never")
            );
        }
    }
    Ok(if held.is_some() { 0 } else { 3 })
}

/// `install-service`: a systemd user unit, enabled and started.
fn install(options: &Options) -> Result<u8, Failure> {
    let root = root(options)?;
    let listen = listen(options);
    let program = std::env::current_exe().map_err(|error| Failure(1, error.to_string()))?;
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .ok_or_else(|| Failure(1, String::from("no HOME for the user unit")))?;
    let unit = config.join("systemd/user/lode-receive.service");
    let text = format!(
        "# Written by `lode-receive install-service` (docs/LOGGING.md §10.3).\n\
         [Unit]\nDescription=lode-receive: logs from Ferrix machines\n\n\
         [Service]\nExecStart={} run --root {} --listen {listen}{}\nRestart=on-failure\n\
         RestartSec=5s\n\n[Install]\nWantedBy=default.target\n",
        program.display(),
        root.display(),
        options
            .local
            .map_or_else(String::new, |address| format!(" --local {address}"))
    );
    if let Some(dir) = unit.parent() {
        std::fs::create_dir_all(dir).map_err(|error| Failure(1, error.to_string()))?;
    }
    lode_net::store::replace(&unit, text.as_bytes())
        .map_err(|error| Failure(1, format!("{}: {error}", unit.display())))?;
    let systemctl = |args: &[&str]| {
        std::process::Command::new("systemctl")
            .arg("--user")
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    };
    let enabled = systemctl(&["daemon-reload"]) && systemctl(&["enable", "lode-receive.service"]);
    let started = enabled && systemctl(&["restart", "lode-receive.service"]);
    if options.json {
        println!(
            "{{\"unit\":{},\"enabled\":{enabled},\"started\":{started}}}",
            quoted(&unit.display().to_string())
        );
    } else {
        println!("{}: enabled {enabled}, started {started}", unit.display());
    }
    Ok(if started { 0 } else { 1 })
}

/// `show`: a machine's records, oldest first, journald's JSON a line.
fn show(options: &Options) -> Result<u8, Failure> {
    let root = root(options)?;
    let dir = options
        .machine
        .as_deref()
        .filter(|dir| !dir.is_empty() && !dir.contains('/') && !dir.starts_with('.'))
        .ok_or_else(|| {
            Failure(
                2,
                String::from("show needs --machine DIR (a name `check` lists)"),
            )
        })?;
    let zone = ferrix_lode_core::time::Zone::utc();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for segment in lode_net::store::segments(&[root.join(dir)]) {
        let mut bytes = Vec::new();
        for record in segment.records() {
            ferrix_lode_core::format::write(
                &record,
                ferrix_lode_core::format::Output::Json,
                &zone,
                &mut bytes,
            );
        }
        std::io::Write::write_all(&mut out, &bytes)
            .map_err(|error| Failure(1, error.to_string()))?;
    }
    std::io::Write::flush(&mut out).map_err(|error| Failure(1, error.to_string()))?;
    Ok(0)
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
