//! Ferrix's package manager: what `/bin/pkg` does, on any root.
//!
//! A package is a newc archive of its files and its record,
//! `lib/ferrix/packages/<name>.toml` (`docs/APPS.md` §6); an installed
//! package is its record in the root, beside the files it lists. So this
//! keeps no database: [`installed`] reads the records, [`install`] unpacks
//! a package whose every file its record vouches for, and [`remove`]
//! deletes what a record lists.
//!
//! Every check is made before the first file is written. An install is
//! refused when a package is not for this machine's architecture, when an
//! entry is not what its record says or a file its record lists is missing,
//! when it is installed already (unless it is to replace it,
//! [`install_replacing`]), when what it depends on is not installed or
//! coming with it (`ferrix_pkg::plan`), and when it would put down a path
//! that is there already -- another package's, or the system's. A removal is
//! refused while an installed package depends on it. An install, a
//! replacement or an upgrade of any number of packages is one transaction
//! ([`transaction`]): all of it, or nothing. A removal of any number of
//! packages is one too ([`remove_all`]).
//!
//! The packages asked for by name are listed in [`manage::REQUESTED`],
//! written in the same transaction as what they put down; what came with
//! them as a dependency is not, so [`manage::unneeded`] can find it again.
//!
//! Upgrades from a repository, and the security fixes waiting, are
//! [`repo`]'s (`docs/UPDATES.md`).
//!
//! Every function takes the root, so the host tests run it in a directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ferrix_cpio::{Archive, FileType};
use ferrix_pkg::plan::plan;
use ferrix_pkg::record::{self, Installed, Record};

pub mod config;
pub mod fetch;
pub mod manage;
pub mod repo;
pub mod services;
pub mod sig;
pub mod transaction;

use transaction::Change;

/// Why something was refused, or failed: the line `pkg` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// `Err` of `text`.
fn refuse<T>(text: String) -> Result<T, Error> {
    Err(Error(text))
}

/// The architecture this program was built for, as a record names it.
#[must_use]
pub const fn this_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "armv7a"
    }
}

/// `path` beneath `root`, a path from the root with no `.` or `..`.
pub(crate) fn under(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_path_buf(), |at, part| at.join(part))
}

fn io_error(path: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |error| Error(format!("{}: {error}", path.display()))
}

/// The packages installed in `root`, by name.
///
/// # Errors
///
/// A record that cannot be read, or does not parse.
pub fn installed(root: &Path) -> Result<Vec<Record>, Error> {
    let dir = under(root, record::RECORDS);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return refuse(format!("{}: {error}", dir.display())),
    };
    let mut records = Vec::new();
    for entry in entries {
        let path = entry.map_err(io_error(&dir))?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(io_error(&path))?;
        let record =
            record::parse(&text).map_err(|error| Error(format!("{}: {error}", path.display())))?;
        records.push(record);
    }
    records.sort_by(|a, b| a.package.name.cmp(&b.package.name));
    Ok(records)
}

/// What `pkg info` says of `record`: the package, then each file.
#[must_use]
pub fn info_lines(record: &Record) -> Vec<String> {
    let package = &record.package;
    let depends: Vec<String> = package.depends.iter().map(ToString::to_string).collect();
    let mut lines = vec![
        format!("name: {}", package.name),
        format!("version: {}", package.version.as_str()),
        format!("description: {}", package.description),
        format!("abi: {}", package.abi.as_str()),
        format!("arch: {}", package.arches.join(", ")),
        format!("depends: {}", depends.join(", ")),
    ];
    for file in &record.files {
        lines.push(match &file.link {
            Some(target) => format!("  /{} -> {target}", file.path),
            None => format!("  /{} {:o} {}", file.path, file.mode, file.size),
        });
    }
    lines
}

/// One entry of a package: a file's bytes or a link's target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// A regular file.
    Bytes(Vec<u8>),
    /// A symbolic link.
    Link(String),
}

/// A package read and checked: its record and what it puts down.
#[derive(Debug, Clone)]
pub struct Package {
    /// Its record.
    pub record: Record,
    /// Each path it installs, its mode and what is there, in the archive's
    /// order.
    entries: Vec<(String, u32, Content)>,
}

/// Read `archive`, a package, and check that every entry is its record's,
/// with the size and digest the record says, and that every file the record
/// lists is there.
///
/// # Errors
///
/// An archive that does not read, a package without a record or with an
/// entry unlike it, or one for another architecture.
pub fn read(archive: &[u8]) -> Result<Package, Error> {
    let prefix = format!("{}/", record::RECORDS);
    let mut record = None;
    let mut entries = Vec::new();
    for entry in Archive::new(archive).entries() {
        let entry = entry.map_err(|error| Error(format!("not a package: {error:?}")))?;
        let mode = entry.mode & 0o7777;
        match entry.file_type() {
            FileType::Regular if entry.name.starts_with(&prefix) => {
                let text = std::str::from_utf8(entry.data)
                    .map_err(|_| Error(format!("{} is not text", entry.name)))?;
                let parsed = record::parse(text)
                    .map_err(|error| Error(format!("{}: {error}", entry.name)))?;
                if record.replace((entry.name.to_owned(), parsed)).is_some() {
                    return refuse("a package with two records".to_owned());
                }
            }
            FileType::Regular => {
                entries.push((
                    entry.name.to_owned(),
                    mode,
                    Content::Bytes(entry.data.to_vec()),
                ));
            }
            FileType::Symlink => {
                let target = entry
                    .symlink_target()
                    .ok_or_else(|| Error(format!("{}: a link that is not text", entry.name)))?;
                entries.push((
                    entry.name.to_owned(),
                    mode,
                    Content::Link(target.to_owned()),
                ));
            }
            FileType::Directory => {}
            _ => return refuse(format!("{}: not a file, a link or a directory", entry.name)),
        }
    }
    let (at, record) = record.ok_or_else(|| Error("a package without a record".to_owned()))?;
    let name = &record.package.name;
    if record::path(name) != at {
        return refuse(format!("{name}'s record is not at {}", record::path(name)));
    }
    let arch = record.package.arches.first().map_or("", String::as_str);
    if arch != this_arch() {
        return refuse(format!(
            "{name} is built for {arch}, and this machine is {}",
            this_arch()
        ));
    }
    for (path, mode, content) in &entries {
        if !ferrix_cpio::is_safe_path(path) {
            return refuse(format!("{name}'s package holds {path}, outside the root"));
        }
        let found = match content {
            Content::Bytes(bytes) => Installed::of(path, *mode, bytes),
            Content::Link(target) => Installed::link(path, target),
        };
        let listed = record
            .files
            .iter()
            .find(|file| file.path == *path)
            .ok_or_else(|| {
                Error(format!(
                    "{name}'s package holds {path}, which its record does not list"
                ))
            })?;
        if *listed != found {
            return refuse(format!("{name}'s {path} is not what its record says"));
        }
    }
    if let Some(missing) = record
        .files
        .iter()
        .find(|file| !entries.iter().any(|(path, _, _)| *path == file.path))
    {
        return refuse(format!(
            "{name}'s record lists {}, which its package does not hold",
            missing.path
        ));
    }
    Ok(Package { record, entries })
}

/// Install `packages` into `root`, together: each after what it depends
/// on. Returns their records, in the order they went in.
///
/// # Errors
///
/// A package installed already, a dependency neither installed nor among
/// `packages`, a path two packages would own or that is in the root already,
/// or a file that could not be written.
pub fn install(root: &Path, packages: Vec<Package>) -> Result<Vec<Record>, Error> {
    let asked = names_of(&packages);
    install_with(root, packages, false, Some(&asked), None)
}

/// The names of `packages`.
fn names_of(packages: &[Package]) -> Vec<String> {
    packages
        .iter()
        .map(|package| package.record.package.name.clone())
        .collect()
}

/// [`install`], where a package of a name that is installed already takes
/// the installed one's place rather than being refused: `pkg install
/// --replace`. Returns the records that went in, in their order, each with
/// the version it replaced, if any.
///
/// Every check [`install`] makes is made first, against the set as it will
/// be: the installed packages without the replaced ones, and the new ones.
/// A path that is in the root already may be put down only where the
/// package being replaced owns it.
///
/// Then every package is put in place in one transaction
/// ([`transaction`]): all of them, or, on a failure, none, the root left as
/// it was. A program that is running keeps the file it was started from,
/// which the rename unlinks rather than writes over.
///
/// # Errors
///
/// As [`install`], less "installed already".
pub fn install_replacing(
    root: &Path,
    packages: Vec<Package>,
) -> Result<Vec<(Record, Option<Record>)>, Error> {
    let asked = names_of(&packages);
    replacing_with(root, packages, Some(&asked))
}

/// [`install_replacing`], adding `asked` to the packages asked for when it
/// is given; an upgrade gives none, so what it pulls in stays a
/// dependency.
pub(crate) fn replacing_with(
    root: &Path,
    packages: Vec<Package>,
    asked: Option<&[String]>,
) -> Result<Vec<(Record, Option<Record>)>, Error> {
    let present = installed(root)?;
    let replaced: Vec<Option<Record>> = packages
        .iter()
        .map(|package| {
            present
                .iter()
                .find(|record| record.package.name == package.record.package.name)
                .cloned()
        })
        .collect();
    let done = install_with(root, packages, true, asked, None)?;
    Ok(done
        .into_iter()
        .map(|record| {
            let old = replaced
                .iter()
                .flatten()
                .find(|old| old.package.name == record.package.name)
                .cloned();
            (record, old)
        })
        .collect())
}

/// [`install`], and [`install_replacing`] when `replace`, adding `asked`
/// to the packages asked for when it is given; its transaction stopped
/// where `stop` says when it is given (the tests').
fn install_with(
    root: &Path,
    packages: Vec<Package>,
    replace: bool,
    asked: Option<&[String]>,
    stop: Option<transaction::Stop>,
) -> Result<Vec<Record>, Error> {
    let present = installed(root)?;
    let replacing = |name: &str| replace && packages.iter().any(|p| p.record.package.name == name);
    if !replace {
        for package in &packages {
            let name = &package.record.package.name;
            if let Some(there) = present.iter().find(|record| record.package.name == *name) {
                return refuse(format!(
                    "{name} {} is installed already; remove it first, or install it with --replace",
                    there.package.version
                ));
            }
        }
    }
    let staying: Vec<Record> = present
        .iter()
        .filter(|record| !replacing(&record.package.name))
        .cloned()
        .collect();
    let old = |name: &str| -> Option<&Record> {
        present
            .iter()
            .find(|record| replacing(name) && record.package.name == name)
    };
    let mut all: Vec<Record> = staying.clone();
    all.extend(packages.iter().map(|package| package.record.clone()));
    let order = plan(&all).map_err(|error| Error(error.to_string()))?;
    // The configuration files each keeps as the person has them
    // (`config`): the package's version goes beside each.
    let mut kept = Vec::new();
    for package in &packages {
        kept.push(config::kept_on_install(root, &present, package)?);
    }
    for (package, kept) in packages.iter().zip(&kept) {
        let name = &package.record.package.name;
        let owned = old(name);
        for (path, _, _) in &package.entries {
            let theirs = owned.is_some_and(|record| record.files.iter().any(|f| f.path == *path));
            if !theirs && !kept.contains(path) && fs::symlink_metadata(under(root, path)).is_ok() {
                return refuse(format!(
                    "{name} would put down /{path}, which is there already"
                ));
            }
        }
    }
    // Every package's files in the plan's order, what only its old version
    // had, then every record: one transaction.
    let mut changes = Vec::new();
    let mut records = Vec::new();
    let mut done = Vec::new();
    for at in order {
        let Some(new) = at.checked_sub(staying.len()) else {
            continue;
        };
        let (Some(package), Some(keeping)) = (packages.get(new), kept.get(new)) else {
            continue;
        };
        for (path, mode, content) in &package.entries {
            let to = if keeping.contains(path) {
                format!("{path}{}", config::DIST)
            } else {
                path.clone()
            };
            changes.push(Change::Put(to, *mode, content.clone()));
        }
        if let Some(record) = old(&package.record.package.name) {
            for file in &record.files {
                if !package
                    .entries
                    .iter()
                    .any(|(path, _, _)| *path == file.path)
                {
                    changes.push(Change::Delete(file.path.clone()));
                }
            }
        }
        records.push(Change::Put(
            record::path(&package.record.package.name),
            0o644,
            Content::Bytes(record::render(&package.record).into_bytes()),
        ));
        done.push(package.record.clone());
    }
    changes.extend(records);
    if let Some(asked) = asked {
        let names = manage::requested_after(root, &present, asked, &[])?;
        changes.push(requested_change(&names));
    }
    transaction::run_until(root, &changes, stop)?;
    Ok(done)
}

/// The change that writes [`manage::REQUESTED`] as `names`.
fn requested_change(names: &std::collections::BTreeSet<String>) -> Change {
    Change::Put(
        manage::REQUESTED.to_owned(),
        0o644,
        Content::Bytes(manage::requested_text(names).into_bytes()),
    )
}

/// `bytes` at `path` with `mode`, written in place.
pub(crate) fn write_plain(path: &Path, mode: u32, bytes: &[u8]) -> Result<(), Error> {
    fs::write(path, bytes).map_err(io_error(path))?;
    set_mode(path, mode)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(io_error(path))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), Error> {
    Ok(())
}

#[cfg(unix)]
pub(crate) fn link(target: &str, path: &Path) -> Result<(), Error> {
    std::os::unix::fs::symlink(target, path).map_err(io_error(path))
}

#[cfg(not(unix))]
pub(crate) fn link(_target: &str, path: &Path) -> Result<(), Error> {
    refuse(format!(
        "{}: no symbolic links on this host",
        path.display()
    ))
}

/// Remove the package `name` from `root`: [`remove_all`] of it alone.
/// Returns its record and the files that were already gone.
///
/// # Errors
///
/// As [`remove_all`].
pub fn remove(root: &Path, name: &str) -> Result<(Record, Vec<String>), Error> {
    remove_all(root, &[name.to_owned()])?
        .into_iter()
        .next()
        .ok_or_else(|| Error(format!("{name} is not installed")))
}

/// Remove the packages `names` from `root`, together, as one transaction
/// ([`transaction`]): every record, then every file each lists, then each
/// directory that held one and is empty now. Returns each record, in the
/// order of `names`, with the files of it that were already gone.
///
/// # Errors
///
/// A name not installed, or named twice, one a package that stays depends
/// on, or a file that could not be set aside; nothing is removed then.
pub fn remove_all(root: &Path, names: &[String]) -> Result<Vec<(Record, Vec<String>)>, Error> {
    remove_until(root, names, None)
}

/// [`remove_all`], its transaction stopped where `stop` says when it is
/// given (the tests').
fn remove_until(
    root: &Path,
    names: &[String],
    stop: Option<transaction::Stop>,
) -> Result<Vec<(Record, Vec<String>)>, Error> {
    let present = installed(root)?;
    let mut going = Vec::new();
    for (at, name) in names.iter().enumerate() {
        if names.iter().take(at).any(|earlier| earlier == name) {
            return refuse(format!("{name} is named twice"));
        }
        let record = present
            .iter()
            .find(|record| record.package.name == *name)
            .cloned()
            .ok_or_else(|| Error(format!("{name} is not installed")))?;
        going.push(record);
    }
    for record in &going {
        let name = &record.package.name;
        if let Some(user) = present.iter().find(|other| {
            !names.contains(&other.package.name)
                && other
                    .package
                    .depends
                    .iter()
                    .any(|dependency| dependency.name == *name)
        }) {
            return refuse(format!(
                "{} depends on {name}; remove it first, or with it",
                user.package.name
            ));
        }
    }
    let mut changes: Vec<Change> = going
        .iter()
        .map(|record| Change::Delete(record::path(&record.package.name)))
        .collect();
    let mut done = Vec::new();
    for record in going {
        let left = config::left_on_remove(root, &record)?;
        let mut gone = Vec::new();
        for file in &record.files {
            if left.contains(&file.path) {
                continue;
            }
            if fs::symlink_metadata(under(root, &file.path)).is_ok() {
                changes.push(Change::Delete(file.path.clone()));
            } else {
                gone.push(file.path.clone());
            }
        }
        done.push((record, gone));
    }
    if manage::requested(root)?.is_some() {
        let names = manage::requested_after(root, &present, &[], names)?;
        changes.push(requested_change(&names));
    }
    transaction::run_until(root, &changes, stop)?;
    Ok(done)
}

/// Say whether each of `names`, installed, was asked for (`requested`) or
/// came as a dependency, in [`manage::REQUESTED`], written as a
/// transaction of its own.
///
/// # Errors
///
/// The list cannot be read or written.
pub fn mark(root: &Path, names: &[String], requested: bool) -> Result<(), Error> {
    let present = installed(root)?;
    let (add, drop): (&[String], &[String]) = if requested {
        (names, &[])
    } else {
        (&[], names)
    };
    let after = manage::requested_after(root, &present, add, drop)?;
    transaction::run_until(root, &[requested_change(&after)], None)
}

/// What a [`rollback`] did: each package as it was before and as it is
/// after, by name; `None` for one it was not.
pub type RolledBack = Vec<(Option<Record>, Option<Record>)>;

/// Put back what the last transaction changed, as one transaction of its
/// own (`docs/PACKAGES.md` §3.5, precondition 3): each path it replaced or
/// removed gets what it held, from the transaction's saved directory, and
/// each path it put down new goes. Every saved file is checked against the
/// size and SHA-256 the listing gave it before anything changes. A rollback
/// is a transaction too, so a second one puts back what the first took
/// away.
///
/// # Errors
///
/// No listing, a saved file missing or not the one listed, or the
/// transaction's own refusals.
pub fn rollback(root: &Path) -> Result<RolledBack, Error> {
    use transaction::Held;
    let last = transaction::read_last(root)?.ok_or_else(|| {
        Error(format!(
            "/{}: there is no transaction to roll back",
            transaction::LAST
        ))
    })?;
    let dir = transaction::saved(root, last.id);
    let mut changes = Vec::new();
    for (at, held) in &last.paths {
        match held {
            Held::Nothing => changes.push(Change::Delete(at.clone())),
            Held::Link(target) => changes.push(Change::Put(
                at.clone(),
                0o777,
                Content::Link(target.clone()),
            )),
            Held::File(mode, size, sha) => {
                let path = under(&dir, at);
                let bytes = fs::read(&path).map_err(|error| {
                    Error(format!(
                        "/{at}'s copy from before the last transaction, {}: {error}: refused, \
                         nothing changed",
                        path.display()
                    ))
                })?;
                if u64::try_from(bytes.len()).ok() != Some(*size)
                    || ferrix_pkg::index::sha256(&bytes) != *sha
                {
                    return refuse(format!(
                        "/{at}'s copy from before the last transaction is not the file it was: \
                         refused, nothing changed"
                    ));
                }
                changes.push(Change::Put(at.clone(), *mode, Content::Bytes(bytes)));
            }
        }
    }
    let before = installed(root)?;
    transaction::run_until(root, &changes, None)?;
    let after = installed(root)?;
    let mut names: Vec<&str> = before
        .iter()
        .chain(after.iter())
        .map(|record| record.package.name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    let find = |records: &[Record], name: &str| {
        records
            .iter()
            .find(|record| record.package.name == name)
            .cloned()
    };
    Ok(names
        .into_iter()
        .map(|name| (find(&before, name), find(&after, name)))
        .filter(|(was, is)| was != is)
        .collect())
}

#[cfg(test)]
mod tests;
