//! `pkg`: Ferrix's package manager (`docs/APPS.md` §7).
//!
//! ```text
//! pkg [--root DIR] list               the packages installed
//! pkg [--root DIR] info NAME          one package: what it is and its files,
//!                                     or what the accepted index says of it
//! pkg [--root DIR] search WORD        the accepted index's packages named or
//!                                     described with WORD
//! pkg [--root DIR] install FILE...    install packages (.fxpkg), together
//! pkg [--root DIR] install [--repo DIR] NAME...
//!                                     fetch, check and install the newest
//!                                     of each from the accepted index, with
//!                                     what they need
//! pkg [--root DIR] install --replace FILE...
//!                                     the same, each in the place of the
//!                                     version installed, if one is
//! pkg [--root DIR] remove NAME...     remove packages, together
//! pkg [--root DIR] autoremove [--yes]  remove what nothing asked for needs
//!                                     (only lists it without --yes)
//! pkg [--root DIR] mark NAME... requested|dependency
//!                                     say whether a package was asked for
//! pkg [--root DIR] verify [NAME...]   each installed file unlike its record
//! pkg [--root DIR] owns PATH          the package a file is from
//! pkg [--root DIR] clean              empty the cache of fetched packages
//! pkg [--root DIR] update [--repo DIR]
//!                                     accept the repository's index
//! pkg [--root DIR] newer              what the accepted index has newer,
//!                                     and the security fixes waiting
//! pkg [--root DIR] upgrade [--repo DIR] [NAME...]
//!                                     fetch, check and put in place the
//!                                     newest of each (every package when
//!                                     none is named), with what it needs
//! pkg [--root DIR] rollback           put back what the last transaction
//!                                     changed, as a transaction of its own
//! ```
//!
//! An argument of `install` with a `/` in it, or ending in `.fxpkg`, is a
//! file; any other is a package's name. One command takes files or names,
//! not both.
//!
//! The repository is `--repo`, or `/etc/pkg/repository`: a directory, or
//! mirrors fetched with the curl app (`docs/UPDATES.md`, `docs/PACKAGES.md`
//! §3.2), `https://` or `http://`. Plain HTTP is taken too, as `test-pkg`'s
//! host server needs: what arrives is checked against the signed index
//! either way, so it costs privacy, not integrity (ledger 12854 L3).
//!
//! Every command that changes the root holds `/var/lib/pkg/lock` while it
//! does, so a second `pkg` waits for the first (`docs/PACKAGES.md` §3.4).
//!
//! The root is `/` unless `--root` names another. A refusal is one line,
//! `pkg: ` and why, on standard error, and the exit status 1; a command line
//! it does not take is the usage and 2.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use pkg::manage::{self, LOCK_WAIT};
use pkg::repo::{self, Updated};
use pkg::transaction::{self, Recovered};
use pkg::{Error, info_lines, install, install_replacing, installed, read, remove_all};

const USAGE: &str = "usage: pkg [--root DIR] list | info NAME | search WORD | \
                     install [--replace] FILE... | install [--repo DIR] NAME... | \
                     remove NAME... | autoremove [--yes] | \
                     mark NAME... requested|dependency | verify [NAME...] | owns PATH | clean | \
                     update [--repo DIR] | newer | upgrade [--repo DIR] [NAME...] | rollback";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut root = PathBuf::from("/");
    if args.first().map(String::as_str) == Some("--root") {
        let Some(dir) = args.get(1).cloned() else {
            return usage();
        };
        root = PathBuf::from(dir);
        let _ = args.drain(..2);
    }
    let Some((command, rest)) = args.split_first() else {
        return usage();
    };
    // A transaction that stopped part way is put right before anything
    // else changes the root.
    let changes = matches!(
        command.as_str(),
        "install" | "remove" | "update" | "upgrade" | "mark" | "clean" | "rollback"
    ) || (command == "autoremove"
        && rest.first().map(String::as_str) == Some("--yes"));
    // Held to the end of main, so that no other pkg changes the root
    // between this one's checks and its transaction.
    let _lock = if changes {
        match manage::lock(&root, LOCK_WAIT).and_then(|file| recover(&root).map(|()| file)) {
            Ok(file) => Some(file),
            Err(error) => {
                let _ = writeln!(std::io::stderr(), "pkg: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    let done = match (command.as_str(), rest) {
        ("list", []) => list(&root),
        ("info", [name]) => info(&root, name),
        ("install", [flag, files @ ..]) if flag == "--replace" && !files.is_empty() => {
            replace_files(&root, files)
        }
        ("install", [flag, repo, names @ ..]) if flag == "--repo" && !names.is_empty() => {
            install_names(&root, Some(repo), names)
        }
        ("install", given) if given.first().is_some_and(|arg| !arg.starts_with("--")) => {
            install_given(&root, given)
        }
        ("search", [word]) => search(&root, word),
        ("remove", names) if !names.is_empty() => remove_names(&root, names),
        ("autoremove", []) => autoremove(&root, false),
        ("autoremove", [flag]) if flag == "--yes" => autoremove(&root, true),
        ("mark", [names @ .., how]) if !names.is_empty() && how == "requested" => {
            mark(&root, names, true)
        }
        ("mark", [names @ .., how]) if !names.is_empty() && how == "dependency" => {
            mark(&root, names, false)
        }
        ("verify", names) => verify(&root, names),
        ("clean", []) => clean(&root),
        ("owns", [path]) => owns(&root, path),
        ("rollback", []) => rollback(&root),
        ("update", []) => update(&root, None),
        ("update", [flag, repo]) if flag == "--repo" => update(&root, Some(repo)),
        ("newer", []) => newer(&root),
        ("upgrade", [flag, repo, names @ ..]) if flag == "--repo" => {
            upgrade(&root, Some(repo), names)
        }
        ("upgrade", names) if !names.first().is_some_and(|n| n.starts_with("--")) => {
            upgrade(&root, None, names)
        }
        _ => return usage(),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "pkg: {error}");
            ExitCode::FAILURE
        }
    }
}

/// [`transaction::recover`], saying what it did.
fn recover(root: &std::path::Path) -> Result<(), Error> {
    match transaction::recover(root)? {
        Some(Recovered::RolledBack) => {
            say(&["pkg: undid a transaction that stopped before it was done".to_owned()])
        }
        Some(Recovered::Finished) => {
            say(&["pkg: finished a transaction that stopped after it was done".to_owned()])
        }
        None => Ok(()),
    }
}

fn usage() -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{USAGE}");
    ExitCode::from(2)
}

/// Each line, to standard output.
fn say(lines: &[String]) -> Result<(), Error> {
    let mut out = std::io::stdout().lock();
    for line in lines {
        writeln!(out, "{line}").map_err(|error| Error(format!("standard output: {error}")))?;
    }
    Ok(())
}

fn list(root: &std::path::Path) -> Result<(), Error> {
    let asked = manage::requested(root)?;
    let lines: Vec<String> = installed(root)?
        .iter()
        .map(|record| {
            let package = &record.package;
            format!(
                "{:<16} {:<10} {}{}",
                package.name,
                package.version.as_str(),
                package.description,
                if manage::is_requested(asked.as_ref(), &package.name) {
                    ""
                } else {
                    "  [dependency]"
                }
            )
        })
        .collect();
    say(&lines)
}

fn info(root: &std::path::Path, name: &str) -> Result<(), Error> {
    let record = installed(root)?
        .into_iter()
        .find(|record| record.package.name == name);
    let from_index = repo::index_info_lines(root, name, record.as_ref())?;
    match (record, from_index) {
        (Some(record), more) => {
            say(&info_lines(&record))?;
            say(&more.unwrap_or_default())
        }
        (None, Some(lines)) => say(&lines),
        (None, None) => Err(Error(format!(
            "{name} is not installed, and no index accepted names it"
        ))),
    }
}

fn search(root: &std::path::Path, word: &str) -> Result<(), Error> {
    say(&repo::search_lines(root, word)?)
}

/// Whether an argument of `install` is a file rather than a package's name.
fn is_file(given: &str) -> bool {
    given.contains('/') || given.ends_with(ferrix_pkg::index::PACKAGE_SUFFIX)
}

/// `install` of files or of names, whichever `given` is.
fn install_given(root: &std::path::Path, given: &[String]) -> Result<(), Error> {
    let files = given.iter().filter(|arg| is_file(arg)).count();
    if files == given.len() {
        return install_files(root, given);
    }
    if files == 0 {
        return install_names(root, None, given);
    }
    Err(Error(
        "install takes package files or names, not both: run it once for each".to_owned(),
    ))
}

fn install_names(
    root: &std::path::Path,
    given: Option<&str>,
    names: &[String],
) -> Result<(), Error> {
    if let Some(file) = names.iter().find(|arg| is_file(arg)) {
        return Err(Error(format!(
            "install --repo takes names, and {file} is a file"
        )));
    }
    let repository = repo::repository(root, given)?;
    let done = repo::install(root, &repository, names, pkg::sig::ANCHORS)?;
    say(&replaced_lines(&done))?;
    say(&kept_lines(root, done.iter().map(|(record, _)| record))?)?;
    restart(root, &done, &[])
}

/// Ask init to stop, reread and restart what the transaction touched
/// ([`pkg::services`]), saying each request that failed.
fn restart(
    root: &std::path::Path,
    put: &[(
        ferrix_pkg::record::Record,
        Option<ferrix_pkg::record::Record>,
    )],
    removed: &[ferrix_pkg::record::Record],
) -> Result<(), Error> {
    let plan = pkg::services::plan(put, removed);
    say(&pkg::services::apply(root, &plan))
}

/// Each file read as a package.
fn read_files(files: &[String]) -> Result<Vec<pkg::Package>, Error> {
    let mut packages = Vec::new();
    for file in files {
        let bytes = std::fs::read(file).map_err(|error| Error(format!("{file}: {error}")))?;
        packages.push(read(&bytes).map_err(|error| Error(format!("{file}: {error}")))?);
    }
    Ok(packages)
}

fn replace_files(root: &std::path::Path, files: &[String]) -> Result<(), Error> {
    let done = install_replacing(root, read_files(files)?)?;
    say(&replaced_lines(&done))?;
    say(&kept_lines(root, done.iter().map(|(record, _)| record))?)?;
    restart(root, &done, &[])
}

/// A line for each package put in place, naming the version it replaced.
fn replaced_lines(
    done: &[(
        ferrix_pkg::record::Record,
        Option<ferrix_pkg::record::Record>,
    )],
) -> Vec<String> {
    done.iter()
        .map(|(record, old)| {
            let package = &record.package;
            match old {
                Some(old) => format!(
                    "pkg: replaced {} {} with {} ({} files)",
                    package.name,
                    old.package.version.as_str(),
                    package.version.as_str(),
                    record.files.len()
                ),
                None => format!(
                    "pkg: installed {} {} ({} files)",
                    package.name,
                    package.version.as_str(),
                    record.files.len()
                ),
            }
        })
        .collect()
}

/// A line for each configuration file of `records` kept as the person had
/// it, the package's version beside it ([`pkg::config::kept_beside`]).
fn kept_lines<'a>(
    root: &std::path::Path,
    records: impl Iterator<Item = &'a ferrix_pkg::record::Record>,
) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    for record in records {
        for path in pkg::config::kept_beside(root, record)? {
            lines.push(format!(
                "pkg: kept your /{path}; {}'s version is /{path}{}",
                record.package.name,
                pkg::config::DIST
            ));
        }
    }
    Ok(lines)
}

fn update(root: &std::path::Path, given: Option<&str>) -> Result<(), Error> {
    let repository = repo::repository(root, given)?;
    let line = match repo::update(root, &repository, pkg::sig::ANCHORS)? {
        Updated::Same(index) => format!(
            "pkg: index {} for {} is the one accepted already",
            index.sequence, index.arch
        ),
        Updated::Accepted(index, before) => format!(
            "pkg: accepted index {} for {} from {}: {} package version(s){}",
            index.sequence,
            index.arch,
            repository.describe(),
            index.entries.len(),
            before.map_or_else(String::new, |old| format!(", in the place of index {old}"))
        ),
    };
    say(&[line])
}

fn newer(root: &std::path::Path) -> Result<(), Error> {
    say(&repo::newer_lines(root)?)
}

fn upgrade(root: &std::path::Path, given: Option<&str>, names: &[String]) -> Result<(), Error> {
    let repository = repo::repository(root, given)?;
    let done = repo::upgrade(root, &repository, names, pkg::sig::ANCHORS)?;
    if done.is_empty() {
        return say(&["pkg: nothing to upgrade".to_owned()]);
    }
    say(&replaced_lines(&done))?;
    say(&kept_lines(root, done.iter().map(|(record, _)| record))?)?;
    restart(root, &done, &[])
}

fn install_files(root: &std::path::Path, files: &[String]) -> Result<(), Error> {
    let done = install(root, read_files(files)?)?;
    let mut lines: Vec<String> = done
        .iter()
        .map(|record| {
            format!(
                "pkg: installed {} {} ({} files)",
                record.package.name,
                record.package.version.as_str(),
                record.files.len()
            )
        })
        .collect();
    lines.extend(kept_lines(root, done.iter())?);
    say(&lines)?;
    let put: Vec<_> = done.into_iter().map(|record| (record, None)).collect();
    restart(root, &put, &[])
}

fn remove_names(root: &std::path::Path, names: &[String]) -> Result<(), Error> {
    remove_saying(root, names)
}

/// [`remove_all`] of `names`, saying what went, and each changed
/// configuration file it left in place ([`pkg::config::left_on_remove`],
/// worked out first, under the lock, from the root as it is).
fn remove_saying(root: &std::path::Path, names: &[String]) -> Result<(), Error> {
    let mut left = Vec::new();
    for record in installed(root)? {
        if names.contains(&record.package.name) {
            for path in pkg::config::left_on_remove(root, &record)? {
                left.push(format!(
                    "pkg: left /{path} in place: it is changed from {}'s",
                    record.package.name
                ));
            }
        }
    }
    let done = remove_all(root, names)?;
    let mut lines = removed_lines(&done);
    lines.extend(left);
    say(&lines)?;
    let removed: Vec<_> = done.into_iter().map(|(record, _)| record).collect();
    restart(root, &[], &removed)
}

/// A line for each package removed, and one for each of its files that was
/// already gone.
fn removed_lines(done: &[(ferrix_pkg::record::Record, Vec<String>)]) -> Vec<String> {
    let mut lines = Vec::new();
    for (record, gone) in done {
        lines.push(format!(
            "pkg: removed {} {} ({} files)",
            record.package.name,
            record.package.version.as_str(),
            record.files.len()
        ));
        lines.extend(
            gone.iter()
                .map(|path| format!("pkg: /{path} was already gone")),
        );
    }
    lines
}

fn autoremove(root: &std::path::Path, yes: bool) -> Result<(), Error> {
    let unneeded = manage::unneeded(root)?;
    if unneeded.is_empty() {
        return say(&[
            "pkg: every package installed is asked for, or needed by one that is".to_owned(),
        ]);
    }
    if !yes {
        let mut lines: Vec<String> = unneeded
            .iter()
            .map(|name| format!("{name}: nothing asked for needs it"))
            .collect();
        lines.push(format!(
            "pkg: {} package(s) would go; pkg autoremove --yes removes them",
            unneeded.len()
        ));
        return say(&lines);
    }
    remove_saying(root, &unneeded)
}

fn mark(root: &std::path::Path, names: &[String], requested: bool) -> Result<(), Error> {
    let present = installed(root)?;
    for name in names {
        if !present.iter().any(|record| record.package.name == *name) {
            return Err(Error(format!("{name} is not installed")));
        }
    }
    pkg::mark(root, names, requested)?;
    say(&names
        .iter()
        .map(|name| {
            format!(
                "pkg: {name} is {}",
                if requested {
                    "asked for"
                } else {
                    "a dependency"
                }
            )
        })
        .collect::<Vec<_>>())
}

fn clean(root: &std::path::Path) -> Result<(), Error> {
    let count = repo::clean(root)?;
    say(&[format!(
        "pkg: removed {count} file(s) from /{}",
        pkg::fetch::CACHE
    )])
}

fn verify(root: &std::path::Path, names: &[String]) -> Result<(), Error> {
    let found = manage::verify(root, names)?;
    say(&found.changed)?;
    if found.damaged.is_empty() {
        let line = if found.changed.is_empty() {
            "pkg: every file is as it was installed"
        } else {
            "pkg: every file is as it was installed, but for the configuration changed"
        };
        return say(&[line.to_owned()]);
    }
    say(&found.damaged)?;
    Err(Error(format!(
        "{} file(s) are not as they were installed",
        found.damaged.len()
    )))
}

/// `pkg rollback`: what the last transaction changed put back
/// ([`pkg::rollback`]), a line for each package it moves, and init asked
/// about their services as after any transaction.
fn rollback(root: &std::path::Path) -> Result<(), Error> {
    let done = pkg::rollback(root)?;
    let mut lines = Vec::new();
    let mut put = Vec::new();
    let mut removed = Vec::new();
    for (was, is) in done {
        match (was, is) {
            (Some(was), Some(is)) => {
                lines.push(format!(
                    "pkg: rolled {} back from {} to {}",
                    is.package.name,
                    was.package.version.as_str(),
                    is.package.version.as_str()
                ));
                put.push((is, Some(was)));
            }
            (None, Some(is)) => {
                lines.push(format!(
                    "pkg: put back {} {}, which the last transaction removed",
                    is.package.name,
                    is.package.version.as_str()
                ));
                put.push((is, None));
            }
            (Some(was), None) => {
                lines.push(format!(
                    "pkg: removed {} {}, which the last transaction installed",
                    was.package.name,
                    was.package.version.as_str()
                ));
                removed.push(was);
            }
            (None, None) => {}
        }
    }
    if lines.is_empty() {
        lines.push("pkg: rolled back the last transaction; no package's version moved".to_owned());
    }
    say(&lines)?;
    restart(root, &put, &removed)
}

fn owns(root: &std::path::Path, path: &str) -> Result<(), Error> {
    match manage::owner(root, path)? {
        Some(record) => say(&[format!(
            "{} {}",
            record.package.name,
            record.package.version.as_str()
        )]),
        None => Err(Error(format!("no package owns {path}"))),
    }
}
