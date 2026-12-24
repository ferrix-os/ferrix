//! What a person does with the packages installed, beyond putting them in
//! and taking them out (`docs/PACKAGES.md` §3.4): the lock two `pkg` take
//! turns at, which packages were asked for, removing what nothing asked for
//! needs, checking the installed files against their records, and finding
//! a file's package.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use ferrix_pkg::record::{Installed, Record};

use crate::{Error, installed, under};

/// The lock every `pkg` that changes the root holds, from the root.
pub const LOCK: &str = "var/lib/pkg/lock";

/// The packages asked for by name, a name a line, from the root.
///
/// A package not in it came with another, as a dependency. With no such
/// file every installed package counts as asked for, so a root an image
/// build made, which has none, loses nothing to [`unneeded`].
pub const REQUESTED: &str = "var/lib/pkg/requested";

/// How long a `pkg` waits for another to let go of [`LOCK`].
pub const LOCK_WAIT: Duration = Duration::from_secs(30);

fn io_error(path: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |error| Error(format!("{}: {error}", path.display()))
}

/// The lock on `root`, held until the file returned is dropped. Waits up to
/// `wait` for another `pkg` to let go of it.
///
/// # Errors
///
/// The lock file cannot be made, or another `pkg` held it all of `wait`.
pub fn lock(root: &Path, wait: Duration) -> Result<fs::File, Error> {
    let path = under(root, LOCK);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(io_error(&path))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(Error(format!(
                    "another pkg is changing this root, and held /{LOCK} for {} s: try again when it is done",
                    wait.as_secs()
                )));
            }
            Err(fs::TryLockError::Error(error)) => return Err(io_error(&path)(error)),
        }
    }
}

/// The names in [`REQUESTED`], or `None` when the root has no such file.
///
/// # Errors
///
/// The file is there and cannot be read.
pub fn requested(root: &Path) -> Result<Option<BTreeSet<String>>, Error> {
    let path = under(root, REQUESTED);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(&path)(error)),
    }
}

/// Whether `name` was asked for, by [`REQUESTED`]'s rule.
#[must_use]
pub fn is_requested(asked: Option<&BTreeSet<String>>, name: &str) -> bool {
    asked.is_none_or(|asked| asked.contains(name))
}

/// [`REQUESTED`]'s text for `names`.
#[must_use]
pub fn requested_text(names: &BTreeSet<String>) -> String {
    let mut text = String::new();
    for name in names {
        text.push_str(name);
        text.push('\n');
    }
    text
}

/// The requested list as it is to be after `add` are asked for and `drop`
/// are gone, from `present`, the packages installed now.
///
/// With no list yet, every package installed counts as asked for, and the
/// list written says so, so that writing it loses nothing.
///
/// # Errors
///
/// The list cannot be read.
pub fn requested_after(
    root: &Path,
    present: &[Record],
    add: &[String],
    drop: &[String],
) -> Result<BTreeSet<String>, Error> {
    let mut names = match requested(root)? {
        Some(names) => names,
        None => present
            .iter()
            .map(|record| record.package.name.clone())
            .collect(),
    };
    names.extend(add.iter().cloned());
    for name in drop {
        let _ = names.remove(name);
    }
    Ok(names)
}

/// The installed packages that nothing asked for needs, directly or through
/// another package, by name. None when the root has no [`REQUESTED`].
///
/// # Errors
///
/// A record or the list that does not read.
pub fn unneeded(root: &Path) -> Result<Vec<String>, Error> {
    let Some(asked) = requested(root)? else {
        return Ok(Vec::new());
    };
    let present = installed(root)?;
    let mut needed: BTreeSet<&str> = BTreeSet::new();
    let mut next: Vec<&str> = present
        .iter()
        .map(|record| record.package.name.as_str())
        .filter(|name| asked.contains(*name))
        .collect();
    // Every name is taken at most once, so this ends within the number of
    // packages installed.
    while let Some(name) = next.pop() {
        if !needed.insert(name) {
            continue;
        }
        if let Some(record) = present.iter().find(|record| record.package.name == name) {
            next.extend(
                record
                    .package
                    .depends
                    .iter()
                    .map(|dependency| dependency.name.as_str()),
            );
        }
    }
    Ok(present
        .iter()
        .map(|record| record.package.name.clone())
        .filter(|name| !needed.contains(name.as_str()))
        .collect())
}

/// What is at `path` now, as a record would list it; `None` when nothing is
/// there.
pub(crate) fn found(root: &Path, file: &Installed) -> Result<Option<Installed>, Error> {
    let path = under(root, &file.path);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(&path)(error)),
    };
    if meta.file_type().is_symlink() {
        let target = fs::read_link(&path).map_err(io_error(&path))?;
        return Ok(Some(Installed::link(&file.path, &target.to_string_lossy())));
    }
    if !meta.is_file() {
        return Ok(Some(Installed {
            path: file.path.clone(),
            mode: 0,
            size: 0,
            digest: [0; ferrix_pkg::record::DIGEST],
            link: None,
        }));
    }
    let bytes = fs::read(&path).map_err(io_error(&path))?;
    Ok(Some(Installed::of(&file.path, mode_of(&meta), &bytes)))
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(_meta: &fs::Metadata) -> u32 {
    0o644
}

/// What `pkg verify` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verified {
    /// A line for each file that is not what its record says.
    pub damaged: Vec<String>,
    /// A line for each configuration file the person changed, which is
    /// theirs to change (`crate::config`).
    pub changed: Vec<String>,
}

/// What `pkg verify` finds of the packages `names` names (every installed
/// one when none): each file not what its record says, and, apart, each
/// configuration file changed from it.
///
/// # Errors
///
/// A name that is not installed, or a record or file that cannot be read.
pub fn verify(root: &Path, names: &[String]) -> Result<Verified, Error> {
    let present = installed(root)?;
    for name in names {
        if !present.iter().any(|record| record.package.name == *name) {
            return Err(Error(format!("{name} is not installed")));
        }
    }
    let mut found_out = Verified::default();
    for record in &present {
        let name = &record.package.name;
        if !names.is_empty() && !names.contains(name) {
            continue;
        }
        for file in &record.files {
            let config = record.package.config.contains(&file.path);
            let Some(now) = found(root, file)? else {
                found_out
                    .damaged
                    .push(format!("{name}: /{} is missing", file.path));
                continue;
            };
            if now == *file {
                continue;
            }
            if config {
                found_out.changed.push(format!(
                    "{name}: /{} is changed from the version installed (a configuration file)",
                    file.path
                ));
                continue;
            }
            let why = match (&file.link, &now.link) {
                (Some(want), Some(have)) => format!("links to {have}, not {want}"),
                (Some(want), None) => format!("is not the link to {want} it was"),
                (None, Some(have)) => format!("is a link to {have}, not a file"),
                (None, None) if now.size != file.size || now.digest != file.digest => {
                    "is not the file it was installed as".to_owned()
                }
                (None, None) => format!("has mode {:o}, not {:o}", now.mode, file.mode),
            };
            found_out
                .damaged
                .push(format!("{name}: /{} {why}", file.path));
        }
    }
    Ok(found_out)
}

/// The package whose record lists `path`, a path from the root with or
/// without its leading `/`.
///
/// # Errors
///
/// A record that does not read.
pub fn owner(root: &Path, path: &str) -> Result<Option<Record>, Error> {
    let path = path.trim_start_matches('/').trim_end_matches('/');
    Ok(installed(root)?
        .into_iter()
        .find(|record| record.files.iter().any(|file| file.path == path)))
}
