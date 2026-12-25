//! The services a transaction touched, and what init is asked to do about
//! them once it is done (`docs/PACKAGES.md` §3.4).
//!
//! A package's services are its unit files in [`UNITS`], the image's unit
//! directory (`docs/INIT.md` §4.1). After a transaction:
//!
//! 1. the units of a package removed, and those an upgrade dropped, are
//!    stopped: their program is gone, and a process left running from a
//!    deleted file is one nobody can upgrade or verify;
//! 2. init reads its units again (`svc daemon-reload`) when any unit file
//!    was put down, replaced or removed;
//! 3. the units an upgrade replaced are restarted if they run
//!    (`svc try-restart`), so the new program is what runs. A unit the
//!    person stopped stays stopped, and a unit new with the upgrade is not
//!    started: that is `svc enable`'s, the administrator's.
//!
//! The transaction is done before init is asked anything, so a service
//! init cannot restart is a line `pkg` says, not a failure: the files are
//! in place either way. Init is asked only on the running system's own
//! root, `/`, and only when `/bin/svc` is there.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use ferrix_pkg::record::Record;

/// The unit directory an image's packages put their units in.
pub const UNITS: &str = "lib/ferrix/units/";

/// The init control client `pkg` asks.
pub const SVC: &str = "/bin/svc";

/// What one transaction asks of init, in the order it is asked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Units to stop: a removed package's, or ones an upgrade dropped.
    pub stop: Vec<String>,
    /// Whether init reads its units again.
    pub reload: bool,
    /// Units to restart if they run: those an upgrade replaced.
    pub restart: Vec<String>,
}

impl Plan {
    /// Whether there is nothing to ask.
    pub fn is_empty(&self) -> bool {
        self.stop.is_empty() && !self.reload && self.restart.is_empty()
    }

    /// The `svc` command lines, in order: one a unit, so that one unit init
    /// refuses does not keep the others from being asked.
    pub fn commands(&self) -> Vec<Vec<String>> {
        let mut commands: Vec<Vec<String>> = self
            .stop
            .iter()
            .map(|unit| vec!["stop".to_owned(), unit.clone()])
            .collect();
        if self.reload {
            commands.push(vec!["daemon-reload".to_owned()]);
        }
        commands.extend(
            self.restart
                .iter()
                .map(|unit| vec!["try-restart".to_owned(), unit.clone()]),
        );
        commands
    }
}

/// Whether a path is a file in [`UNITS`]: a unit, a drop-in or a link.
fn in_units(path: &str) -> bool {
    path.starts_with(UNITS)
}

/// The units of a record that init can run by name: files directly in
/// [`UNITS`] ending in `.service`, not templates (`name@.service`, which
/// run only as an instance someone made).
pub fn units(record: &Record) -> BTreeSet<String> {
    record
        .files
        .iter()
        .filter_map(|file| file.path.strip_prefix(UNITS))
        .filter(|name| !name.contains('/') && !name.contains('@'))
        .filter(|name| name.len() > ".service".len() && name.ends_with(".service"))
        .map(str::to_owned)
        .collect()
}

/// Whether a record puts anything in [`UNITS`].
fn touches_units(record: &Record) -> bool {
    record.files.iter().any(|file| in_units(&file.path))
}

/// What to ask of init after `put` (each package put down, with the
/// record it replaced) and `removed` (each package removed).
pub fn plan(put: &[(Record, Option<Record>)], removed: &[Record]) -> Plan {
    let mut stop = BTreeSet::new();
    let mut restart = BTreeSet::new();
    let mut reload = false;
    for record in removed {
        reload |= touches_units(record);
        stop.extend(units(record));
    }
    for (new, old) in put {
        reload |= touches_units(new);
        let Some(old) = old else {
            continue;
        };
        reload |= touches_units(old);
        let (now, before) = (units(new), units(old));
        stop.extend(before.difference(&now).cloned());
        restart.extend(before.intersection(&now).cloned());
    }
    Plan {
        stop: stop.into_iter().collect(),
        reload,
        restart: restart.into_iter().collect(),
    }
}

/// Ask init what `plan` says, on the running system: a line for each
/// command that failed, and none when every one went through. Nothing is
/// asked on any root but `/`, nor without [`SVC`].
pub fn apply(root: &Path, plan: &Plan) -> Vec<String> {
    if plan.is_empty() || root != Path::new("/") || !Path::new(SVC).is_file() {
        return Vec::new();
    }
    apply_with(plan, |args| {
        let output = Command::new(SVC)
            .args(args)
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&output.stderr);
            Err(said.trim().to_owned())
        }
    })
}

/// [`apply`] with `run` running each `svc` command line: the host tests'
/// way in.
pub fn apply_with(
    plan: &Plan,
    mut run: impl FnMut(&[String]) -> Result<(), String>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for args in plan.commands() {
        if let Err(why) = run(&args) {
            lines.push(format!(
                "pkg: svc {} failed ({why}); the packages are in place",
                args.join(" ")
            ));
        }
    }
    lines
}
