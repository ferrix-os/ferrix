//! Upgrades from a repository (`docs/UPDATES.md` §2.1): `pkg update`,
//! `pkg newer` and `pkg upgrade`.
//!
//! A repository is a directory, or a list of mirrors on the web
//! ([`crate::fetch`]), with one directory per architecture, each holding
//! `index.toml` and the package files it names. `pkg update` reads
//! this architecture's index, checks it, and keeps it in the root as the
//! accepted index, [`ACCEPTED`]; `newer` and `upgrade` read only the
//! accepted one, so what an upgrade fetches is what `update` checked. An
//! index older than the accepted one is refused: a repository, or whoever
//! stands between it and the machine, cannot take a machine back to an
//! index that lacks a fix it has already seen.
//!
//! Every index and package carries a signature beside it ([`crate::sig`]),
//! verified before anything else is read of it.
//!
//! An upgrade checks every file it fetches against the accepted index --
//! its size, its SHA-256, its signature, and that its record is the package and version
//! the index names, with the dependencies the index resolved -- before
//! [`crate::install_replacing`] makes any of its own checks, and before one
//! file is written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use crate::fetch::Source;
use crate::fetch::{self, INDEX_LIMIT, PACKAGE_LIMIT, SIGNATURE_LIMIT};

use ferrix_pkg::index::{self, Entry, Index};
use ferrix_pkg::record::Record;
use ferrix_sigverify::Anchor;

use crate::{Error, Package, installed, read, replacing_with, sig, this_arch, under};

/// The file naming the repository, from the root: its first line.
pub const REPOSITORY: &str = "etc/pkg/repository";

/// The accepted index, from the root.
pub const ACCEPTED: &str = "var/lib/pkg/index.toml";

/// An index's file name in an architecture's directory.
pub const INDEX: &str = "index.toml";

fn refuse<T>(text: String) -> Result<T, Error> {
    Err(Error(text))
}

/// The repository: `given`, or the root's [`REPOSITORY`]. A directory,
/// written as a path or a `file://` URL, or mirrors on the web.
///
/// In the file, blank lines and lines from `#` are passed over. The first
/// line that is left says which: a directory, and it alone is the
/// repository; or an `https://` or `http://` URL, and it and each URL after
/// it are mirrors, tried in that order ([`fetch::is_url`]).
///
/// # Errors
///
/// No repository named, or a URL `pkg` will not fetch from.
pub fn repository(root: &Path, given: Option<&str>) -> Result<Source, Error> {
    let lines: Vec<String> = match given {
        Some(text) => vec![text.to_owned()],
        None => {
            let file = under(root, REPOSITORY);
            let text = match fs::read_to_string(&file) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return refuse(format!(
                        "no repository: name one with --repo, or in /{REPOSITORY}"
                    ));
                }
                Err(error) => return refuse(format!("{}: {error}", file.display())),
            };
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_owned)
                .collect()
        }
    };
    let Some(first) = lines.first() else {
        return refuse(format!("/{REPOSITORY} names no repository"));
    };
    if fetch::is_url(first) {
        for mirror in &lines {
            fetch::check_url(mirror)?;
        }
        return Ok(Source::Web(lines));
    }
    let dir = first.strip_prefix("file://").unwrap_or(first);
    if dir.is_empty() {
        return refuse(format!("/{REPOSITORY} names no repository"));
    }
    Ok(Source::Dir(PathBuf::from(dir)))
}

/// The accepted index and its bytes, if one has been accepted.
///
/// # Errors
///
/// An accepted index that cannot be read or does not parse.
pub fn accepted(root: &Path) -> Result<Option<(Index, Vec<u8>)>, Error> {
    let path = under(root, ACCEPTED);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return refuse(format!("{}: {error}", path.display())),
    };
    let index = parse(&bytes).map_err(|Error(why)| Error(format!("/{ACCEPTED}: {why}")))?;
    Ok(Some((index, bytes)))
}

/// `bytes` read as an index for this machine.
fn parse(bytes: &[u8]) -> Result<Index, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error("an index is not text".to_owned()))?;
    let index = index::parse(text).map_err(|error| Error(error.to_string()))?;
    if index.arch != this_arch() {
        return refuse(format!(
            "the index is for {}, and this machine is {}",
            index.arch,
            this_arch()
        ));
    }
    Ok(index)
}

/// What `pkg update` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Updated {
    /// The repository's index is the accepted one already.
    Same(Index),
    /// The repository's index was accepted, in the place of the sequence
    /// accepted before, if any.
    Accepted(Index, Option<u64>),
}

/// `file`'s signature in `repository`, or the refusal that says it has
/// none.
fn signature(repository: &Source, file: &str, what: &str) -> Result<Vec<u8>, Error> {
    let name = format!("{file}{}", sig::SUFFIX);
    if fetch::missing(repository, &name) {
        return refuse(format!("{what} has no signature, {name}: refused"));
    }
    match fetch::fetch(repository, &name, SIGNATURE_LIMIT) {
        Ok(block) => Ok(block.bytes),
        Err(Error(why)) => refuse(format!(
            "{what} has no signature, {name}, that came ({why}): refused"
        )),
    }
}

/// `pkg update`: read `repository`'s index for this architecture and its
/// signature, check both, and keep the index as the accepted one.
///
/// The signature is verified under `anchors` before the index is read,
/// with the accepted index's sequence as the floor, and the sequence the
/// index says must be the one it signs.
///
/// # Errors
///
/// An index or signature that cannot be read, a signature refused, an index
/// that does not parse, is for another architecture, is older than the
/// accepted one, or has its sequence and other contents; or a file that
/// could not be written.
pub fn update(root: &Path, repository: &Source, anchors: &[Anchor]) -> Result<Updated, Error> {
    let what = "the repository's index";
    let bytes = fetch::fetch(repository, INDEX, INDEX_LIMIT)?.bytes;
    let block = signature(repository, INDEX, what)?;
    let before = accepted(root)?;
    let floor = match &before {
        Some((old, _)) => signed_sequence(old.sequence)?,
        None => 0,
    };
    let signed = sig::check(&block, sig::INDEX_SUBJECT, floor, &bytes, anchors)
        .map_err(|Error(why)| Error(format!("{what}: {why}")))?;
    let index = parse(&bytes).map_err(|Error(why)| Error(format!("the repository's {why}")))?;
    if signed_sequence(index.sequence)? != signed {
        return refuse(format!(
            "{what} says it is {}, and its signature names {signed}: refused",
            index.sequence
        ));
    }
    if let Some((old, old_bytes)) = &before {
        // The verifier's floor has refused an older index already
        // (BelowFloor), so this cannot be reached while the signed sequence
        // is the index's: it is kept as the second check, so that the
        // refusal does not rest on the signature's floor alone.
        if index.sequence < old.sequence {
            return refuse(format!(
                "the repository's index {} is older than the one accepted, {}: refused",
                index.sequence, old.sequence
            ));
        }
        if index.sequence == old.sequence {
            if bytes == *old_bytes {
                return Ok(Updated::Same(index));
            }
            return refuse(format!(
                "the repository's index {} is not the index {} accepted before: refused",
                index.sequence, old.sequence
            ));
        }
    }
    keep(root, ACCEPTED, &bytes)?;
    Ok(Updated::Accepted(
        index,
        before.map(|(old, _)| old.sequence),
    ))
}

/// An index's sequence as the security version its signature carries.
fn signed_sequence(sequence: u64) -> Result<u32, Error> {
    u32::try_from(sequence).map_err(|_| {
        Error(format!(
            "index {sequence} is past what a signature can name"
        ))
    })
}

/// `bytes` at `path` under `root`, written beside it and renamed into place.
fn keep(root: &Path, path: &str, bytes: &[u8]) -> Result<(), Error> {
    let target = under(root, path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| Error(format!("{}: {error}", parent.display())))?;
    }
    let partial = target.with_extension("partial");
    fs::write(&partial, bytes).map_err(|error| Error(format!("{}: {error}", partial.display())))?;
    fs::rename(&partial, &target).map_err(|error| Error(format!("{}: {error}", target.display())))
}

/// The accepted index, or the refusal that says to run `pkg update`.
fn accepted_or_refuse(root: &Path) -> Result<Index, Error> {
    match accepted(root)? {
        Some((index, _)) => Ok(index),
        None => refuse("no index accepted yet: run pkg update".to_owned()),
    }
}

/// What `pkg newer` says: a line per installed package the accepted index
/// has a newer version of, one per security fix that version brings, and a
/// last line counting both.
///
/// # Errors
///
/// No accepted index, or one or a record that does not read.
pub fn newer_lines(root: &Path) -> Result<Vec<String>, Error> {
    let index = accepted_or_refuse(root)?;
    let records = installed(root)?;
    let newer = index.newer(&records);
    let mut lines = Vec::new();
    let mut fixed = 0;
    for package in &newer {
        lines.push(format!(
            "{} {} -> {}{}",
            package.name,
            package.installed,
            package.newest.version,
            if package.fixes.is_empty() {
                ""
            } else {
                "  (security)"
            }
        ));
        for fix in &package.fixes {
            lines.push(format!(
                "  security fix in {}: {}",
                fix.version,
                fix.advisory.as_deref().unwrap_or_default()
            ));
        }
        if !package.fixes.is_empty() {
            fixed += 1;
        }
    }
    lines.push(match newer.len() {
        0 => format!(
            "pkg: every package is the newest of index {}",
            index.sequence
        ),
        count => format!(
            "pkg: {count} package(s) have a newer version, {fixed} with a security fix (index {})",
            index.sequence
        ),
    });
    Ok(lines)
}

/// `entry`'s file, from the root's [`fetch::CACHE`] when a copy there
/// is the one the index names, else fetched from `repository`; with its
/// signature, and checked against both. A package from the web that passes
/// is kept in the cache.
fn fetched(
    root: &Path,
    repository: &Source,
    entry: &Entry,
    anchors: &[Anchor],
) -> Result<Package, Error> {
    let what = format!("{} {}", entry.name, entry.version);
    if entry.size > PACKAGE_LIMIT {
        return refuse(format!(
            "{what}: the index says {} is {} bytes, past the {PACKAGE_LIMIT} a package may be: refused",
            entry.file, entry.size
        ));
    }
    let cached = under(root, &format!("{}/{}", fetch::CACHE, entry.file));
    let web = matches!(repository, Source::Web(_));
    let bytes = match fs::read(&cached) {
        Ok(bytes)
            if web
                && u64::try_from(bytes.len()).ok() == Some(entry.size)
                && index::sha256(&bytes) == entry.sha256 =>
        {
            bytes
        }
        _ => {
            fetch::fetch(repository, &entry.file, entry.size)
                .map_err(|Error(why)| Error(format!("{what}: {why}")))?
                .bytes
        }
    };
    let block = signature(repository, &entry.file, &what)?;

    if u64::try_from(bytes.len()).ok() != Some(entry.size) {
        return refuse(format!(
            "{what}: {} is {} bytes, and the index says {}: refused",
            entry.file,
            bytes.len(),
            entry.size
        ));
    }
    if index::sha256(&bytes) != entry.sha256 {
        return refuse(format!(
            "{what}: {} is not the file the index names (its SHA-256 differs): refused",
            entry.file
        ));
    }
    let _ = sig::check(&block, &entry.name, 0, &bytes, anchors)
        .map_err(|Error(why)| Error(format!("{what}: {why}")))?;
    let package = read(&bytes).map_err(|Error(why)| Error(format!("{what}: {why}")))?;
    let found = &package.record.package;
    if found.name != entry.name || found.version != entry.version || found.depends != entry.depends
    {
        return refuse(format!(
            "{what}: {} holds {} {}, which is not the package the index names: refused",
            entry.file, found.name, found.version
        ));
    }
    if web {
        keep(root, &format!("{}/{}", fetch::CACHE, entry.file), &bytes)?;
    }
    Ok(package)
}

/// `pkg clean`: empty the root's [`fetch::CACHE`]. Returns how many files
/// went.
///
/// # Errors
///
/// A file there that could not be deleted.
pub fn clean(root: &Path) -> Result<usize, Error> {
    let dir = under(root, fetch::CACHE);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return refuse(format!("{}: {error}", dir.display())),
    };
    let mut count = 0;
    for entry in entries {
        let path = entry
            .map_err(|error| Error(format!("{}: {error}", dir.display())))?
            .path();
        fs::remove_file(&path).map_err(|error| Error(format!("{}: {error}", path.display())))?;
        count += 1;
    }
    Ok(count)
}

/// `pkg upgrade`: the newest version of each package `names` names (every
/// installed one when it names none) that the accepted index has, with what
/// it needs, fetched from `repository`, checked, and put in place together.
/// Returns what went in, each with the version it replaced, if any.
///
/// # Errors
///
/// No accepted index, a name not installed or not in it, a dependency
/// neither the root nor the index has, a file not the one the index names
/// or with no signature `anchors` verify for it, or any refusal of
/// [`crate::install_replacing`]'s.
pub fn upgrade(
    root: &Path,
    repository: &Source,
    names: &[String],
    anchors: &[Anchor],
) -> Result<Vec<(Record, Option<Record>)>, Error> {
    let index = accepted_or_refuse(root)?;
    let records = installed(root)?;
    let chosen = index
        .upgrade(&records, names)
        .map_err(|error| Error(error.to_string()))?;
    let packages = chosen
        .into_iter()
        .map(|entry| fetched(root, repository, entry, anchors))
        .collect::<Result<Vec<_>, _>>()?;
    if packages.is_empty() {
        return Ok(Vec::new());
    }
    replacing_with(root, packages, None)
}

/// `pkg install NAME...`: the newest version of each package `names`
/// names that the accepted index has, none of them installed, with what
/// they need, fetched from `repository`, checked as [`upgrade`] checks, and
/// put in place together. The named packages count as asked for, what they
/// pull in as dependencies. Returns what went in, each with the version it
/// replaced: a dependency installed too old is replaced.
///
/// # Errors
///
/// No accepted index, a name installed or not in it, a dependency neither
/// the root nor the index has, a file not the one the index names or with
/// no signature `anchors` verify for it, or any refusal of
/// [`crate::install_replacing`]'s.
pub fn install(
    root: &Path,
    repository: &Source,
    names: &[String],
    anchors: &[Anchor],
) -> Result<Vec<(Record, Option<Record>)>, Error> {
    let index = accepted_or_refuse(root)?;
    let records = installed(root)?;
    let chosen = index
        .install(&records, names)
        .map_err(|error| Error(error.to_string()))?;
    let packages = chosen
        .into_iter()
        .map(|entry| fetched(root, repository, entry, anchors))
        .collect::<Result<Vec<_>, _>>()?;
    replacing_with(root, packages, Some(names))
}

/// What `pkg search WORD` says: a line for the newest version of each
/// package in the accepted index whose name or description holds `word`,
/// letter case aside, marked when it is installed.
///
/// # Errors
///
/// No accepted index, a record that does not read, or nothing that
/// matches.
pub fn search_lines(root: &Path, word: &str) -> Result<Vec<String>, Error> {
    let index = accepted_or_refuse(root)?;
    let records = installed(root)?;
    let word = word.to_ascii_lowercase();
    let lines: Vec<String> = index
        .latest()
        .into_iter()
        .filter(|entry| {
            entry.name.contains(&word)
                || entry
                    .description
                    .as_deref()
                    .is_some_and(|text| text.to_ascii_lowercase().contains(&word))
        })
        .map(|entry| {
            let have = records
                .iter()
                .find(|record| record.package.name == entry.name)
                .map_or_else(String::new, |record| {
                    format!("  [installed {}]", record.package.version.as_str())
                });
            format!(
                "{:<16} {:<10} {}{have}",
                entry.name,
                entry.version.as_str(),
                entry.description.as_deref().unwrap_or_default()
            )
        })
        .collect();
    if lines.is_empty() {
        return refuse(format!(
            "nothing in index {} is named or described with {word}",
            index.sequence
        ));
    }
    Ok(lines)
}

/// What `pkg info NAME` adds from the accepted index, if one is accepted:
/// for a package installed, the newer version the index has, if any; for
/// one not installed, the newest version's lines. None when the index has
/// nothing to say of it.
///
/// # Errors
///
/// An accepted index that does not read.
pub fn index_info_lines(
    root: &Path,
    name: &str,
    have: Option<&Record>,
) -> Result<Option<Vec<String>>, Error> {
    let Some((index, _)) = accepted(root)? else {
        return Ok(None);
    };
    let Some(newest) = index.newest(name) else {
        return Ok(None);
    };
    if let Some(record) = have {
        if newest.version <= record.package.version {
            return Ok(None);
        }
        return Ok(Some(vec![format!(
            "newer: {} in index {} (pkg upgrade {name})",
            newest.version.as_str(),
            index.sequence
        )]));
    }
    let depends: Vec<String> = newest.depends.iter().map(ToString::to_string).collect();
    Ok(Some(vec![
        format!("name: {}", newest.name),
        format!("version: {}", newest.version.as_str()),
        format!(
            "description: {}",
            newest.description.as_deref().unwrap_or_default()
        ),
        format!("depends: {}", depends.join(", ")),
        format!("size: {} bytes", newest.size),
        format!(
            "not installed: in index {}, pkg install {name} fetches it",
            index.sequence
        ),
    ]))
}
