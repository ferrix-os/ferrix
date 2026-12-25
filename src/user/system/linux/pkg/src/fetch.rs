//! Where a repository's bytes come from (`docs/PACKAGES.md` §3.2): a
//! directory, or a list of mirrors fetched over HTTPS by the curl app.
//!
//! Nothing here checks what it brings: every check `pkg` makes -- the
//! signature, the size and digest the index names, the record -- runs on
//! the bytes in memory afterwards, whichever way they came. TLS is not the
//! trust; the signatures are. What this does bound is how much it takes:
//! no fetch reads more than its limit, so a mirror cannot fill the memory
//! or the disk with a file larger than the index says.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Error, this_arch};

/// The curl app's program, as its package installs it.
pub const CURL: &str = "/bin/curl";

/// The most an index may be.
pub const INDEX_LIMIT: u64 = 4 << 20;

/// The most a signature may be: SIGNING.md §1.2's block.
pub const SIGNATURE_LIMIT: u64 = 4096;

/// The most any package may be, whatever its index says.
pub const PACKAGE_LIMIT: u64 = 1 << 30;

/// How long one fetch may take, in seconds.
const TIMEOUT_SECONDS: &str = "900";

/// A repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A directory: one directory per architecture beneath it.
    Dir(PathBuf),
    /// Mirrors, each a base URL with one directory per architecture
    /// beneath it, tried in order.
    Web(Vec<String>),
}

impl Source {
    /// How a line of `pkg`'s output names it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Source::Dir(dir) => dir.display().to_string(),
            Source::Web(mirrors) => mirrors.first().cloned().unwrap_or_default(),
        }
    }
}

/// Whether `text` names a repository on the web.
#[must_use]
pub fn is_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

/// Whether `url` may be fetched: a base URL with a host, and nothing in it
/// curl would read as more than one URL or as an option.
///
/// # Errors
///
/// The refusal, saying what is wrong with it.
pub fn check_url(url: &str) -> Result<(), Error> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| Error(format!("{url}: a mirror is an https:// or http:// URL")))?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() {
        return Err(Error(format!("{url}: no host")));
    }
    if let Some(bad) = url.chars().find(|c| {
        c.is_whitespace() || c.is_control() || matches!(c, '{' | '}' | '[' | ']' | '#' | '?')
    }) {
        return Err(Error(format!(
            "{url}: {bad:?} has no place in a mirror's URL"
        )));
    }
    Ok(())
}

/// What one fetch brought, and from where.
#[derive(Debug, Clone)]
pub struct Fetched {
    /// Its bytes.
    pub bytes: Vec<u8>,
    /// The path or URL they came from.
    pub from: String,
}

/// `file` in `source`'s directory for this architecture, no more than
/// `limit` bytes of it.
///
/// A mirror that cannot give it is passed over for the next; the error
/// names each one's failure. One that gives it gives it: what is wrong
/// with the bytes is for the caller to refuse, and is not retried.
///
/// # Errors
///
/// No mirror gave the file, or it is longer than `limit`.
pub fn fetch(source: &Source, file: &str, limit: u64) -> Result<Fetched, Error> {
    match source {
        Source::Dir(dir) => {
            let path = dir.join(this_arch()).join(file);
            let bytes = read_bounded(&path, limit)?;
            Ok(Fetched {
                bytes,
                from: path.display().to_string(),
            })
        }
        Source::Web(mirrors) => {
            let mut failures = Vec::new();
            for mirror in mirrors {
                let url = format!("{}/{}/{file}", mirror.trim_end_matches('/'), this_arch());
                match curl(&url, limit, mirror.starts_with("http://")) {
                    Ok(bytes) => return Ok(Fetched { bytes, from: url }),
                    Err(Error(why)) => failures.push(why),
                }
            }
            Err(Error(failures.join("; ")))
        }
    }
}

/// Whether `file` is missing from `source`, as against failing to come.
/// Only a directory can say; for a mirror a missing file is a failure as
/// any other.
#[must_use]
pub fn missing(source: &Source, file: &str) -> bool {
    match source {
        Source::Dir(dir) => !dir.join(this_arch()).join(file).exists(),
        Source::Web(_) => false,
    }
}

/// `path`'s bytes, refused past `limit`.
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    let file =
        fs::File::open(path).map_err(|error| Error(format!("{}: {error}", path.display())))?;
    let mut bytes = Vec::new();
    let _ = file
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| Error(format!("{}: {error}", path.display())))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(Error(format!(
            "{} is longer than the {limit} bytes it may be: refused",
            path.display()
        )));
    }
    Ok(bytes)
}

/// `url`'s bytes, fetched by curl, refused past `limit`; plain HTTP only
/// when `http` (a repository named `http://`, as `test-pkg`'s is).
///
/// The bound is `pkg`'s, not curl's `--max-filesize`: a mirror need send no
/// length, and curl's versions differ in when they stop. `pkg` reads one
/// byte past the limit at most, then kills curl, whose writes then fail.
fn curl(url: &str, limit: u64, http: bool) -> Result<Vec<u8>, Error> {
    check_url(url)?;
    let protocols = if http { "=https,http" } else { "=https" };
    let mut child = Command::new(CURL)
        .args([
            "--fail",
            "--globoff",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            protocols,
            "--proto-redir",
            protocols,
            "--max-time",
            TIMEOUT_SECONDS,
            "--output",
            "-",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Error(format!(
                    "{url}: {CURL} is not here, and pkg fetches with it: install the curl package"
                ))
            } else {
                Error(format!("{url}: {CURL}: {error}"))
            }
        })?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(|| Error(format!("{url}: no output from curl")))?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes);
    let over = u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit;
    if over {
        // Cut the transfer: what is past the limit is never read.
        let _ = child.kill();
    }
    let mut said = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut said);
    }
    let status = child
        .wait()
        .map_err(|error| Error(format!("{url}: curl: {error}")))?;
    if over {
        return Err(Error(format!(
            "{url} is longer than the {limit} bytes it may be: refused"
        )));
    }
    let _ = read.map_err(|error| Error(format!("{url}: {error}")))?;
    if !status.success() {
        let why = said.lines().last().unwrap_or("curl failed").trim();
        return Err(Error(format!("{url}: {why}")));
    }
    Ok(bytes)
}

/// The download cache, from the root: packages kept after they passed
/// every check, so that a second fetch of one is not needed.
pub const CACHE: &str = "var/cache/pkg";
