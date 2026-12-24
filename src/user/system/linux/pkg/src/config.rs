//! Configuration files (`docs/PACKAGES.md` §3.4): the paths a package's
//! `[package] config` names, under `etc/`, which a person may change.
//!
//! An install or upgrade puts a package's version of one in place only
//! where the person has not changed it: where nothing is there, or the file
//! there is still the one the version being replaced installed. Otherwise it
//! keeps the person's file and puts the package's beside it, as
//! `<path>`[`DIST`]. A removal leaves a changed one in place.
//!
//! Which files those are is worked out from the records and the root alone,
//! before the transaction ([`kept_on_install`], [`left_on_remove`]), under
//! the lock: so `pkg` can say what it kept, and the transaction does what
//! it said.

use std::path::Path;

use ferrix_pkg::record::Record;

use crate::manage::found;
use crate::{Error, Package, under};

/// What the package's version of a kept configuration file is put down as,
/// beside the person's.
pub const DIST: &str = ".pkg-dist";

/// Whether the person changed `path` from what `record` installed there:
/// something is at the path and it is not the record's file.
fn changed(root: &Path, record: &Record, path: &str) -> Result<bool, Error> {
    let Some(listed) = record.files.iter().find(|file| file.path == path) else {
        return Ok(false);
    };
    Ok(found(root, listed)?.is_some_and(|now| now != *listed))
}

/// The configuration files of `package` that installing it into `root`,
/// where `present` is installed, keeps as the person has them, putting the
/// package's version beside each: one there that the version being
/// replaced installed and the person changed, and one there that no
/// package owns, as a removal leaves a changed one. One another package
/// owns is not kept: the install refuses it as there already.
///
/// # Errors
///
/// A file that cannot be read.
pub fn kept_on_install(
    root: &Path,
    present: &[Record],
    package: &Package,
) -> Result<Vec<String>, Error> {
    let name = &package.record.package.name;
    let mut kept = Vec::new();
    for path in &package.record.package.config {
        if std::fs::symlink_metadata(under(root, path)).is_err() {
            continue;
        }
        let owner = present
            .iter()
            .find(|record| record.files.iter().any(|file| file.path == *path));
        let keep = match owner {
            // Changed, unless to just what the new version holds.
            Some(old) if old.package.name == *name => {
                changed(root, old, path)?
                    && !package.record.files.iter().any(|file| {
                        file.path == *path
                            && found(root, file).ok().flatten().as_ref() == Some(file)
                    })
            }
            Some(_) => false,
            None => true,
        };
        if keep {
            kept.push(path.clone());
        }
    }
    Ok(kept)
}

/// The configuration files of `record` that removing it leaves in place:
/// each the person changed from what it installed.
///
/// # Errors
///
/// A file that cannot be read.
pub fn left_on_remove(root: &Path, record: &Record) -> Result<Vec<String>, Error> {
    let mut left = Vec::new();
    for path in &record.package.config {
        if changed(root, record, path)? {
            left.push(path.clone());
        }
    }
    Ok(left)
}

/// The configuration files of `record`, just put in place, that were kept
/// as the person had them: each whose `<path>`[`DIST`] holds exactly the
/// version `record` lists. One left from an older version holds another.
///
/// # Errors
///
/// A file that cannot be read.
pub fn kept_beside(root: &Path, record: &Record) -> Result<Vec<String>, Error> {
    let mut kept = Vec::new();
    for path in &record.package.config {
        let Some(listed) = record.files.iter().find(|file| file.path == *path) else {
            continue;
        };
        let mut beside = listed.clone();
        beside.path = format!("{path}{DIST}");
        if found(root, &beside)?.as_ref() == Some(&beside) {
            kept.push(path.clone());
        }
    }
    Ok(kept)
}
