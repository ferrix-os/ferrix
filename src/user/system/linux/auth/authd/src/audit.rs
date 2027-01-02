//! The audit log (`docs/AUTH.md` §3.6): one line per conversation's end and
//! per credential change, on standard output for init's per-unit log and
//! appended with `fsync` to `/var/log/ferrix/auth.log`, there with the time
//! before it: init's log has its own.
//!
//! A line never holds a secret, its length or a hash. What it holds is
//! chosen by the caller of [`Audit::line`] from fixed words and names that
//! the protocol's alphabets already limit, so a line cannot be forged into
//! two by a name with a newline in it.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The size past which the log is rotated once, to `auth.log.1`.
const ROTATE_AT: u64 = 1024 * 1024;

/// Where audit lines go.
#[derive(Debug)]
pub(crate) struct Audit {
    path: PathBuf,
    file: Option<File>,
}

impl Audit {
    /// A log at `path`, opened when first written.
    pub(crate) fn at(path: &Path) -> Audit {
        Audit {
            path: path.to_owned(),
            file: None,
        }
    }

    /// Write one line: `auth: ` and the fields, space separated.
    pub(crate) fn line(&mut self, fields: &[(&str, &str)]) {
        let mut text = String::from("auth:");
        for (key, value) in fields {
            let value: String = value
                .chars()
                .map(|c| {
                    if c.is_whitespace() || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            text.push_str(&format!(" {key}={value}"));
        }
        say(&text);
        if let Err(error) = self.append(&text) {
            say(&format!(
                "authd: the audit log {} could not be written: {error}",
                self.path.display()
            ));
        }
    }

    fn append(&mut self, text: &str) -> io::Result<()> {
        if std::fs::metadata(&self.path).is_ok_and(|meta| meta.len() > ROTATE_AT) {
            self.file = None;
            std::fs::rename(&self.path, self.path.with_extension("log.1"))?;
        }
        if self.file.is_none() {
            self.file = Some(
                OpenOptions::new()
                    .append(true)
                    .create(true)
                    .mode(0o600)
                    .open(&self.path)?,
            );
        }
        let file = self.file.as_mut().ok_or(io::ErrorKind::NotFound)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        writeln!(file, "{} {text}", utc(now.map_or(0, |now| now.as_secs())))?;
        file.sync_data()
    }
}

/// `seconds` since 1970 as RFC 3339 writes it, in UTC: `2027-01-01T22:31:50Z`.
fn utc(seconds: u64) -> String {
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's `civil_from_days`, for days from 1970 on: a year that
    // begins in March, in eras of 400 years.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    format!(
        "{:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        era * 400 + year + next,
        of_day / 3_600,
        of_day / 60 % 60,
        of_day % 60
    )
}

/// One line on standard output, which init keeps in the unit's log.
pub(crate) fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_in_utc() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_399, "2000-02-28T23:59:59Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
            (1_798_842_710, "2027-01-01T22:31:50Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(utc(seconds), text);
        }
    }

    #[test]
    fn a_line_in_the_file_begins_with_its_time() {
        let path = std::env::temp_dir().join(format!("authd-audit-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Audit::at(&path).line(&[("service", "su"), ("result", "failed")]);
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let (time, line) = text.split_once(' ').unwrap();
        assert!(
            time.len() == 20 && time.starts_with("20") && time.ends_with('Z'),
            "{text}"
        );
        assert_eq!(line, "auth: service=su result=failed\n");
    }
}
