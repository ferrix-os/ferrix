//! The person's rules over what the receiver takes in: how much is kept, what a
//! record is labelled, whose its client's network is, and which records are
//! told of. All of it from `~/.config/ferrix/lode`, read again when a file
//! there changes; `lode-viewer` reads the same labels and networks.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ferrix_lode_core::alert::{self, Alerts};
use ferrix_lode_core::client::{self, CLIENT};
use ferrix_lode_core::label::{self, LABEL, Label};
use ferrix_lode_core::nets::Nets;
use ferrix_lode_core::record::Record;

use crate::grants::{self, Grant, Grants, Spent};
use crate::keep::Keep;
use crate::notify::{Outbox, Target, open_to_others};
use crate::store::now_us;

/// How often the files are looked at.
const LOOK: Duration = Duration::from_secs(5);
/// A record older than this is history, and nobody is told of it: a store
/// taken in for the first time is not news.
const NEWS_US: u64 = 3_600_000_000;

/// The table of networks' file, beside the stores: it is no setting.
pub const NETS: &str = ".networks.tsv.gz";

/// The largest table read.
const NETS_MAX: usize = 256 * 1024 * 1024;

/// The files, and what each is for.
const FILES: [&str; 5] = [
    "keep.conf",
    "labels.rules",
    "alerts.rules",
    "ntfy.conf",
    grants::FILE,
];

/// The rules, as last read.
#[derive(Debug)]
struct Rules {
    /// Each file's time when it was read, the table's last.
    stamps: [Option<SystemTime>; 6],
    /// When they were last looked at.
    looked: Instant,
    /// How much is kept.
    keep: Keep,
    /// The labels.
    labels: Vec<Label>,
    /// The alerts, and what they have counted.
    alerts: Alerts,
    /// Where they go: with where that is, so it is only begun again for
    /// another.
    outbox: Option<(Target, Arc<Outbox>)>,
    /// Whose the networks are.
    nets: Arc<Nets>,
    /// Which programs may send.
    grants: Grants,
    /// What each of them sent.
    spent: Spent,
}

/// The rules, kept up to date.
#[derive(Debug)]
pub struct Watch {
    /// The directory they are in, if there is one.
    dir: Option<PathBuf>,
    /// The table of networks.
    nets: PathBuf,
    /// The clock alerts count by.
    began: Instant,
    /// The rules.
    rules: Mutex<Rules>,
}

impl Watch {
    /// The rules in `dir`, and the table of networks under `root`.
    #[must_use]
    pub fn new(dir: Option<PathBuf>, root: &Path) -> Watch {
        let watch = Watch {
            dir,
            nets: root.join(NETS),
            began: Instant::now(),
            rules: Mutex::new(Rules {
                stamps: [None; 6],
                looked: Instant::now(),
                keep: Keep::default(),
                labels: label::parse(label::BUILTIN).unwrap_or_default(),
                alerts: Alerts::default(),
                outbox: None,
                nets: Arc::default(),
                grants: Grants::default(),
                spent: Spent::default(),
            }),
        };
        if let Ok(mut rules) = watch.rules.lock() {
            watch.read(&mut rules);
        }
        watch
    }

    /// The path of file `at` of [`FILES`], or of the table.
    fn path(&self, at: usize) -> Option<PathBuf> {
        match FILES.get(at) {
            Some(name) => self.dir.as_ref().map(|dir| dir.join(name)),
            None => Some(self.nets.clone()),
        }
    }

    /// Read again what changed. A file that does not read is said, and what was
    /// read of it before stays.
    fn read(&self, rules: &mut Rules) {
        rules.looked = Instant::now();
        for at in 0..rules.stamps.len() {
            let Some(path) = self.path(at) else {
                continue;
            };
            let stamp = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok();
            let Some(was) = rules.stamps.get_mut(at) else {
                continue;
            };
            if *was == stamp {
                continue;
            }
            *was = stamp;
            let done = match FILES.get(at) {
                Some(name) => {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    rules.take(name, &text, &path)
                }
                None => {
                    let table = std::fs::read(&path)
                        .ok()
                        .and_then(|bytes| ferrix_lode_core::gzip::unpack(&bytes, NETS_MAX))
                        .and_then(|bytes| String::from_utf8(bytes).ok());
                    rules.nets = Arc::new(Nets::read(&table.unwrap_or_default()));
                    Ok(format!("{} networks", rules.nets.len()))
                }
            };
            match done {
                Ok(what) => println!("lode-receive: {}: {what}", path.display()),
                Err(why) => println!("lode-receive: {}: {why}; not used", path.display()),
            }
        }
    }

    /// The rules, looked at again when that is due.
    fn with<T>(&self, take: impl FnOnce(&mut Rules) -> T) -> Option<T> {
        let mut rules = self.rules.lock().ok()?;
        if rules.looked.elapsed() >= LOOK {
            self.read(&mut rules);
        }
        Some(take(&mut rules))
    }

    /// The grant of the token in `authorization`. The file is looked at each
    /// time: a grant taken away lets nobody in from then on.
    #[must_use]
    pub fn granted(&self, authorization: &str) -> Option<Grant> {
        let mut rules = self.rules.lock().ok()?;
        self.read(&mut rules);
        rules.grants.of(authorization).cloned()
    }

    /// Count `bytes` that `grant` sent; the seconds to wait when it may not.
    ///
    /// # Errors
    ///
    /// When that is more than it may send.
    pub fn spend(&self, grant: &Grant, bytes: usize) -> Result<(), u64> {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.with(|rules| rules.spent.add(grant, bytes, now_us()))
            .unwrap_or(Err(60))
    }

    /// How much is kept.
    #[must_use]
    pub fn keep(&self) -> Keep {
        self.with(|rules| rules.keep.clone()).unwrap_or_default()
    }

    /// Put on `records`, to be stored, their client's network and whose it is
    /// today.
    pub fn name_clients(&self, records: &mut [Record]) {
        let Some(nets) = self.with(|rules| Arc::clone(&rules.nets)) else {
            return;
        };
        for record in records {
            if let Some(network) = client::of(record) {
                record.push(CLIENT, network.as_bytes());
            }
            nets.add_to(record);
        }
    }

    /// Tell of those of `records` an alert is for.
    pub fn look_at(&self, records: &[Record]) {
        let now = now_us();
        let at = u64::try_from(self.began.elapsed().as_micros()).unwrap_or(u64::MAX);
        let _ = self.with(|rules| {
            if rules.alerts.is_empty() {
                return;
            }
            let mut fired = Vec::new();
            for record in records {
                if record.realtime_us.saturating_add(NEWS_US) < now {
                    continue;
                }
                let mut seen = record.clone();
                if let Some(network) = client::of(&seen) {
                    seen.push(CLIENT, network.as_bytes());
                }
                if let Some(label) = label::of(&rules.labels, &seen).map(str::to_owned) {
                    seen.push(LABEL, label.as_bytes());
                }
                rules.alerts.observe(&seen, at, &mut fired);
            }
            for each in &fired {
                println!("lode-receive: alert {} for {}", each.name, each.source);
                if let Some((_, outbox)) = &rules.outbox {
                    outbox.tell(each);
                }
            }
        });
    }
}

impl Rules {
    /// Take file `name`'s `text`. What there is in it now.
    fn take(&mut self, name: &str, text: &str, path: &Path) -> Result<String, String> {
        let wrong = |error: ferrix_lode_core::limit::RuleError| {
            format!("line {}: {}", error.line, error.why)
        };
        match name {
            "keep.conf" => {
                self.keep = Keep::parse(text)?;
                Ok(String::from("how much is kept"))
            }
            "labels.rules" => {
                let own = label::parse(text).map_err(wrong)?;
                let count = own.len();
                let builtin = label::parse(label::BUILTIN).unwrap_or_default();
                self.labels = label::together(own, builtin);
                Ok(format!("{count} rules of your own"))
            }
            "alerts.rules" => {
                let alerts = alert::parse(text).map_err(wrong)?;
                let count = alerts.len();
                self.alerts = Alerts::new(alerts);
                Ok(format!("{count} alerts"))
            }
            grants::FILE => {
                // What does not read lets nobody in, and not whom it did before.
                self.grants = Grants::default();
                if open_to_others(path) {
                    return Err(String::from("others may read it; `chmod 600` it"));
                }
                self.grants = Grants::parse(text)?;
                Ok(format!("{} programs may send", self.grants.all().len()))
            }
            _ => {
                if text.trim().is_empty() {
                    self.outbox = None;
                    return Ok(String::from("alerts go nowhere"));
                }
                let target = Target::parse(text)?;
                if open_to_others(path) {
                    return Err(String::from("others may read it; `chmod 600` it"));
                }
                if self.outbox.as_ref().is_none_or(|(was, _)| *was != target) {
                    self.outbox = Some((target.clone(), Outbox::start(target)));
                }
                Ok(String::from("where alerts go"))
            }
        }
    }
}
