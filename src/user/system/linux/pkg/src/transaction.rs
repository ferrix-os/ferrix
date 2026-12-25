//! One install, replacement or upgrade of any number of packages as one
//! transaction (`docs/UPDATES.md` §2.3): it is all done, or a failure
//! leaves the root as it was, and a run that stopped part way is put back
//! by the next `pkg` that changes the root ([`recover`]).
//!
//! A btrfs snapshot would be the natural rollback (`docs/APPS.md` §7), but
//! Ferrix's btrfs writer refuses a volume holding one, so `pkg` keeps the
//! old files itself until the new ones are all in place:
//!
//! 1. **Stage.** Every new file is written beside its place, as
//!    `<name>.pkg-new`. Nothing in use has changed; a failure removes them.
//! 2. **Journal.** [`JOURNAL`] lists every path the transaction changes and
//!    whether something was there, under the word `swapping`.
//! 3. **Swap.** Each path that holds something is renamed aside, as
//!    `<name>.pkg-old`, and its new file renamed into its place; a path only
//!    an old version had is renamed aside and nothing put there. The
//!    records come last. A failure here puts every `.pkg-old` back and
//!    removes every new file, from the journal.
//! 4. **Commit.** The journal's word becomes `committed`, and only then are
//!    the `.pkg-old` files deleted and the journal removed.
//!
//! A program that is running keeps the file it started from, which the
//! renames unlink rather than write over.
//!
//! **What the last transaction replaced is kept** (`docs/PACKAGES.md` §3.5,
//! precondition 3), so [`rollback`] can put it back. Before the commit,
//! [`LAST`]`.new` lists each path the transaction changes, and for each
//! path that held something its mode and, for a file, its size and SHA-256,
//! for a link its target. Once committed, each `.pkg-old` is moved into the
//! transaction's own directory, `var/lib/pkg/saved-<id>/`, rather than
//! deleted; only then is `LAST.new` renamed to [`LAST`], and the directories
//! of the transactions before removed. So a run stopped anywhere leaves the
//! old listing with its directory or the new one with its own, never a
//! listing of a transaction that did not commit.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::{Content, Error, link, under, write_plain};

/// The journal, from the root.
pub const JOURNAL: &str = "var/lib/pkg/transaction";

/// What a staged file's name adds.
pub const NEW: &str = ".pkg-new";

/// What a file set aside adds.
pub const OLD: &str = ".pkg-old";

/// The journal's first line.
const HEADER: &str = "pkg transaction 1";

/// The listing of the last transaction committed, from the root.
pub const LAST: &str = "var/lib/pkg/last";

/// The listing's first line.
const LAST_HEADER: &str = "pkg last 1";

/// Where a transaction's files set aside are kept, from the root, before
/// its id.
const SAVED: &str = "var/lib/pkg/saved-";

/// What a path held before a transaction, as the listing says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    /// Nothing: the transaction put something new there.
    Nothing,
    /// A file of this mode, size and SHA-256.
    File(u32, u64, [u8; 32]),
    /// A link to this target.
    Link(String),
}

/// The last transaction: its id, and what each path it changed held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Last {
    pub(crate) id: u64,
    pub(crate) paths: Vec<(String, Held)>,
}

/// The directory a transaction's files set aside are kept in.
pub(crate) fn saved(root: &Path, id: u64) -> PathBuf {
    under(root, &format!("{SAVED}{id}"))
}

/// `bytes` as lower-case hex.
fn hex(bytes: &[u8]) -> String {
    ferrix_pkg::index::hex(bytes)
}

/// `text`'s bytes, from hex.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len() / 2)
        .map(|n| {
            text.get(2 * n..2 * n + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        })
        .collect()
}

/// The listing's text.
fn render_last(last: &Last) -> String {
    let mut text = format!("{LAST_HEADER}\nid {}\n", last.id);
    for (at, held) in &last.paths {
        let line = match held {
            Held::Nothing => format!("n {at}"),
            Held::File(mode, size, sha) => format!("f {mode:o} {size} {} {at}", hex(sha)),
            Held::Link(target) => format!("l {} {at}", hex(target.as_bytes())),
        };
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// A listing read back; `None` for one `pkg` did not write.
fn parse_last(text: &str) -> Option<Last> {
    let mut lines = text.lines();
    if lines.next() != Some(LAST_HEADER) {
        return None;
    }
    let id = lines.next()?.strip_prefix("id ")?.parse().ok()?;
    let mut paths = Vec::new();
    for line in lines {
        let (kind, rest) = line.split_once(' ')?;
        let (held, at) = match kind {
            "n" => (Held::Nothing, rest),
            "f" => {
                let mut words = rest.splitn(4, ' ');
                let mode = u32::from_str_radix(words.next()?, 8).ok()?;
                let size = words.next()?.parse().ok()?;
                let sha: [u8; 32] = unhex(words.next()?)?.try_into().ok()?;
                (Held::File(mode, size, sha), words.next()?)
            }
            "l" => {
                let (target, at) = rest.split_once(' ')?;
                (Held::Link(String::from_utf8(unhex(target)?).ok()?), at)
            }
            _ => return None,
        };
        if !ferrix_cpio::is_safe_path(at) {
            return None;
        }
        paths.push((at.to_owned(), held));
    }
    Some(Last { id, paths })
}

/// The last transaction's listing, if there is one.
///
/// # Errors
///
/// A listing that does not read, or one `pkg` did not write.
pub(crate) fn read_last(root: &Path) -> Result<Option<Last>, Error> {
    read_listing(&under(root, LAST))
}

fn read_listing(path: &Path) -> Result<Option<Last>, Error> {
    match fs::read_to_string(path) {
        Ok(text) => parse_last(&text)
            .map(Some)
            .ok_or_else(|| Error(format!("{} is not a listing pkg wrote", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(path)(error)),
    }
}

/// What `path` holds now, as the listing says it.
fn held(path: &Path) -> Result<Held, Error> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Held::Nothing),
        Err(error) => return Err(io_error(path)(error)),
    };
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).map_err(io_error(path))?;
        return Ok(Held::Link(target.to_string_lossy().into_owned()));
    }
    let bytes = fs::read(path).map_err(io_error(path))?;
    Ok(Held::File(
        mode_of(&meta),
        u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        ferrix_pkg::index::sha256(&bytes),
    ))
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

/// Write `text` to `path` whole: beside it first, synced, then renamed.
fn write_whole(path: &Path, text: &str) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    let partial = beside(path, ".partial");
    let mut file = fs::File::create(&partial).map_err(io_error(&partial))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(io_error(&partial))?;
    fs::rename(&partial, path).map_err(io_error(path))
}

/// One change of a transaction.
#[derive(Debug, Clone)]
pub(crate) enum Change {
    /// Put this at the path, with this mode.
    Put(String, u32, Content),
    /// Remove what is at the path: a file only an old version had.
    Delete(String),
}

/// What happens to one path, as the journal lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Something was there and a new file takes its place: `r`.
    Replace,
    /// Nothing was there and a new file goes there: `n`.
    New,
    /// Something was there and goes: `d`.
    Delete,
}

impl Step {
    const fn letter(self) -> char {
        match self {
            Step::Replace => 'r',
            Step::New => 'n',
            Step::Delete => 'd',
        }
    }

    fn from_letter(letter: &str) -> Option<Step> {
        match letter {
            "r" => Some(Step::Replace),
            "n" => Some(Step::New),
            "d" => Some(Step::Delete),
            _ => None,
        }
    }
}

/// `path` with `suffix` added to its name.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn io_error(path: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |error| Error(format!("{}: {error}", path.display()))
}

/// Whether anything is at `path`, a dangling link included.
fn there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Remove `path`'s file if it is there.
fn remove_if_there(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(path)(error)),
    }
}

/// Each directory above `path` up to `root` that is empty, removed.
fn prune(root: &Path, path: &Path) {
    let mut at = path.to_path_buf();
    while at.pop() && at != root && fs::remove_dir(&at).is_ok() {}
}

/// Write the journal: `state`, then each step and its path.
fn write_journal(root: &Path, state: &str, steps: &[(Step, String)]) -> Result<(), Error> {
    let path = under(root, JOURNAL);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    let mut text = format!("{HEADER}\n{state}\n");
    for (step, at) in steps {
        text.push(step.letter());
        text.push(' ');
        text.push_str(at);
        text.push('\n');
    }
    let partial = beside(&path, ".partial");
    let mut file = fs::File::create(&partial).map_err(io_error(&partial))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(io_error(&partial))?;
    fs::rename(&partial, &path).map_err(io_error(&path))
}

/// A journal: its state, and each step with its path.
type Journal = (String, Vec<(Step, String)>);

/// Read the journal: its state and steps, if there is one.
fn read_journal(root: &Path) -> Result<Option<Journal>, Error> {
    let path = under(root, JOURNAL);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(&path)(error)),
    };
    let mut lines = text.lines();
    let bad = || {
        Error(format!(
            "/{JOURNAL} is not a journal pkg wrote; nothing was done"
        ))
    };
    if lines.next() != Some(HEADER) {
        return Err(bad());
    }
    let state = lines.next().ok_or_else(bad)?.to_owned();
    if state != "swapping" && state != "committed" {
        return Err(bad());
    }
    let mut steps = Vec::new();
    for line in lines {
        let (letter, at) = line.split_once(' ').ok_or_else(bad)?;
        let step = Step::from_letter(letter).ok_or_else(bad)?;
        if !ferrix_cpio::is_safe_path(at) {
            return Err(bad());
        }
        steps.push((step, at.to_owned()));
    }
    Ok(Some((state, steps)))
}

/// Put back every path of `steps` as it was before the swap, from what is
/// there: whatever was set aside goes back, every new file goes.
fn roll_back(root: &Path, steps: &[(Step, String)]) -> Result<(), Error> {
    let mut first_error = None;
    for (step, at) in steps.iter().rev() {
        let target = under(root, at);
        let old = beside(&target, OLD);
        let new = beside(&target, NEW);
        let done = match step {
            Step::Replace | Step::Delete => {
                let back = if there(&old) {
                    fs::rename(&old, &target).map_err(io_error(&target))
                } else {
                    Ok(())
                };
                back.and_then(|()| remove_if_there(&new))
            }
            Step::New => {
                // Staged and not moved, or moved into its place.
                let gone = if there(&new) {
                    remove_if_there(&new)
                } else {
                    remove_if_there(&target)
                };
                prune(root, &target);
                gone
            }
        };
        if let Err(error) = done {
            let _ = first_error.get_or_insert(error);
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => {
            remove_if_there(&beside(&under(root, LAST), ".new"))?;
            remove_if_there(&under(root, JOURNAL))
        }
    }
}

/// Finish a committed transaction: move what was set aside into its saved
/// directory (or delete it, when there is no listing to keep it by), prune
/// the directories a deletion emptied, make its listing the last, remove
/// the saved directories of the transactions before it, then the journal.
/// Each step is one a stopped run can take again.
fn finish(root: &Path, steps: &[(Step, String)]) -> Result<(), Error> {
    let listing = beside(&under(root, LAST), ".new");
    let keeping = read_listing(&listing)?;
    for (step, at) in steps {
        let target = under(root, at);
        if *step != Step::New {
            let old = beside(&target, OLD);
            match &keeping {
                Some(last) if there(&old) => {
                    let into = saved(root, last.id).join(at);
                    if let Some(parent) = into.parent() {
                        fs::create_dir_all(parent).map_err(io_error(parent))?;
                    }
                    remove_if_there(&into)?;
                    fs::rename(&old, &into).map_err(io_error(&into))?;
                }
                _ => remove_if_there(&old)?,
            }
        }
        if *step == Step::Delete {
            prune(root, &target);
        }
    }
    if keeping.is_some() {
        fs::rename(&listing, under(root, LAST)).map_err(io_error(&listing))?;
    }
    if let Some(last) = read_last(root)? {
        remove_saved_but(root, last.id)?;
    }
    remove_if_there(&under(root, JOURNAL))
}

/// Remove every saved directory but `id`'s.
fn remove_saved_but(root: &Path, id: u64) -> Result<(), Error> {
    let parent = saved(root, id);
    let Some(dir) = parent.parent() else {
        return Ok(());
    };
    let keep = format!("saved-{id}");
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_error(dir)(error)),
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("saved-") && name != keep {
            fs::remove_dir_all(entry.path()).map_err(io_error(&entry.path()))?;
        }
    }
    Ok(())
}

/// What [`recover`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovered {
    /// A transaction stopped before its commit, and was undone.
    RolledBack,
    /// A transaction stopped after its commit, and was finished.
    Finished,
}

/// Put right a transaction that stopped part way, from its journal: undo
/// it if it had not committed, finish it if it had. `None` when there was
/// none.
///
/// # Errors
///
/// A journal that does not read, or a file that could not be put back.
pub fn recover(root: &Path) -> Result<Option<Recovered>, Error> {
    let Some((state, steps)) = read_journal(root)? else {
        return Ok(None);
    };
    if state == "committed" {
        finish(root, &steps)?;
        Ok(Some(Recovered::Finished))
    } else {
        roll_back(root, &steps)?;
        Ok(Some(Recovered::RolledBack))
    }
}

/// Where the tests stop a transaction's swap, after so many renames: dead,
/// as a power cut would, or as a failed rename would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "only the tests stop a transaction")
)]
pub(crate) enum Stop {
    /// Return at once, undoing nothing: the next `pkg` must.
    Crash(usize),
    /// Fail as a rename that went wrong does.
    Fail(usize),
    /// Return just after the commit, before anything set aside is kept:
    /// dead, as a power cut there would leave it.
    Committed,
}

/// Make `changes` as one transaction, stopped where `stop` says when it is
/// given (the tests').
///
/// # Errors
///
/// A transaction already in the journal, something in the way of a file
/// being set aside, or a file that could not be written or renamed; every
/// change is undone first, and the error says so.
pub(crate) fn run_until(root: &Path, changes: &[Change], stop: Option<Stop>) -> Result<(), Error> {
    if read_journal(root)?.is_some() {
        return Err(Error(format!(
            "/{JOURNAL}: a transaction stopped part way; the next pkg that changes the root puts it right"
        )));
    }
    let mut steps = Vec::new();
    for change in changes {
        let (Change::Put(at, _, _) | Change::Delete(at)) = change;
        if at.contains('\n') {
            return Err(Error(format!("a path with a line break: {at:?}")));
        }
        let was = there(&under(root, at));
        match change {
            Change::Put(..) => {
                steps.push((if was { Step::Replace } else { Step::New }, at.clone()));
            }
            Change::Delete(_) if was => steps.push((Step::Delete, at.clone())),
            Change::Delete(_) => {}
        }
    }
    // Whatever is set aside must be the transaction's own, so that undoing
    // it puts back only what it moved.
    if let Some((_, at)) = steps
        .iter()
        .find(|(step, at)| *step != Step::New && there(&beside(&under(root, at), OLD)))
    {
        return Err(Error(format!(
            "/{at}{OLD} is in the way of /{at} being set aside: refused, nothing changed"
        )));
    }
    // What each path holds now, for the listing the commit makes the last.
    let mut paths = Vec::new();
    for (_, at) in &steps {
        paths.push((at.clone(), held(&under(root, at))?));
    }
    let id = read_last(root).ok().flatten().map_or(1, |last| last.id + 1);
    let last = Last { id, paths };
    // 1. Stage.
    let staged = stage(root, changes);
    if let Err(error) = staged {
        unstage(root, changes);
        return Err(error);
    }
    // 2. Journal.
    if let Err(error) = write_journal(root, "swapping", &steps) {
        unstage(root, changes);
        let _ = remove_if_there(&under(root, JOURNAL));
        return Err(error);
    }
    // 3. Swap.
    let limit = match stop {
        Some(Stop::Crash(after) | Stop::Fail(after)) => Some(after),
        Some(Stop::Committed) | None => None,
    };
    let swapped = swap(root, &steps, limit);
    if let Some(error) = swapped.err() {
        if matches!(stop, Some(Stop::Crash(_))) {
            return Err(error);
        }
        return Err(match roll_back(root, &steps) {
            Ok(()) => Error(format!("{error}; every change undone, nothing changed")),
            Err(again) => Error(format!(
                "{error}; undoing it failed too ({again}): the next pkg that changes the root tries again"
            )),
        });
    }
    // 4. The listing, then the commit, then what was set aside kept.
    let listed = write_whole(&beside(&under(root, LAST), ".new"), &render_last(&last))
        .and_then(|()| write_journal(root, "committed", &steps));
    if let Err(error) = listed {
        return Err(match roll_back(root, &steps) {
            Ok(()) => Error(format!("{error}; every change undone, nothing changed")),
            Err(again) => Error(format!("{error}; undoing it failed too ({again})")),
        });
    }
    if stop == Some(Stop::Committed) {
        return Err(Error("stopped after the commit".to_owned()));
    }
    finish(root, &steps)
}

/// Write every new file beside its place.
fn stage(root: &Path, changes: &[Change]) -> Result<(), Error> {
    for change in changes {
        let Change::Put(at, mode, content) = change else {
            continue;
        };
        let target = under(root, at);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        let new = beside(&target, NEW);
        remove_if_there(&new)?;
        match content {
            Content::Bytes(bytes) => write_plain(&new, *mode, bytes)?,
            Content::Link(to) => link(to, &new)?,
        }
    }
    Ok(())
}

/// Remove every staged file, and the directories staging made that are
/// empty again.
fn unstage(root: &Path, changes: &[Change]) {
    for change in changes {
        if let Change::Put(at, _, _) = change {
            let target = under(root, at);
            let _ = remove_if_there(&beside(&target, NEW));
            prune(root, &beside(&target, NEW));
        }
    }
}

/// The swap: each step's renames, in order; `stop_after` renames at most.
fn swap(root: &Path, steps: &[(Step, String)], stop_after: Option<usize>) -> Result<(), Error> {
    let mut renames = 0_usize;
    let mut rename = |from: &Path, to: &Path| -> Result<(), Error> {
        if stop_after.is_some_and(|limit| renames >= limit) {
            return Err(Error("stopped".to_owned()));
        }
        renames += 1;
        fs::rename(from, to)
            .map_err(|error| Error(format!("{} to {}: {error}", from.display(), to.display())))
    };
    for (step, at) in steps {
        let target = under(root, at);
        match step {
            Step::Replace => {
                rename(&target, &beside(&target, OLD))?;
                rename(&beside(&target, NEW), &target)?;
            }
            Step::New => rename(&beside(&target, NEW), &target)?,
            Step::Delete => rename(&target, &beside(&target, OLD))?,
        }
    }
    Ok(())
}
