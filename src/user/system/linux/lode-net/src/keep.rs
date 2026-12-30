//! How much is kept: each store a ring, its oldest segment gone when a new
//! one would take it past its size (`docs/LOGGING.md` §10.5).
//!
//! ```text
//! # ~/.config/ferrix/lode/keep.conf
//! keep *                        max 1G
//! keep host-demo.example.org    max 500M for 1y
//! total 5G
//! ```
//!
//! The first line that names a store, by a glob of its directory's name, says
//! how it is kept; without the file each has 1 GiB, and all of them 5 GiB. The
//! segment being written is never removed, so a store holds a segment more than
//! its size at the most: segments are an eighth of it, and never over 16 MiB.

use std::fs;
use std::path::Path;

use ferrix_lode_core::filter::glob;
use ferrix_lode_core::retention::{Class, Kept, size_bytes, span_seconds, vacuum};

use crate::store::{SEGMENT_MAX, now_us, segments};

/// The size of a store no line names.
const EACH: u64 = 1 << 30;
/// The size of all of them.
const TOTAL: u64 = 5 << 30;
/// The smallest size: less keeps nothing worth keeping.
const LEAST: u64 = 1 << 20;

/// How one store is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// Its size, in bytes.
    pub max: u64,
    /// How long, in microseconds, if that is limited.
    pub age: Option<u64>,
}

impl Limit {
    /// The largest a segment of the store is let grow.
    #[must_use]
    pub fn segment(&self) -> u64 {
        (self.max / 8).clamp(64 * 1024, SEGMENT_MAX)
    }
}

/// How every store is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keep {
    /// Globs of stores' names and their limits, the first that matches used.
    each: Vec<(String, Limit)>,
    /// The size of all of them.
    total: u64,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep {
            each: Vec::new(),
            total: TOTAL,
        }
    }
}

impl Keep {
    /// Read a `keep.conf`.
    ///
    /// # Errors
    ///
    /// The first line that does not read, with its number.
    pub fn parse(text: &str) -> Result<Keep, String> {
        let mut keep = Keep::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.split_once('#').map_or(line, |(before, _)| before);
            let wrong = |why: &str| format!("line {}: {why}", index + 1);
            let size = |text: &str| {
                size_bytes(text)
                    .filter(|&size| size >= LEAST)
                    .ok_or_else(|| wrong("a size of at least 1M, as `500M` or `2G`"))
            };
            match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                [] => {}
                ["total", text] => keep.total = size(text)?,
                ["keep", store, "max", text, age @ ..] => {
                    let age = match age {
                        [] => None,
                        ["for", age] => Some(
                            span_seconds(age)
                                .and_then(|seconds| seconds.checked_mul(1_000_000))
                                .filter(|&age| age > 0)
                                .ok_or_else(|| wrong("an age, as `90d` or `1y`"))?,
                        ),
                        _ => return Err(wrong("keep STORE max SIZE [for AGE]")),
                    };
                    let limit = Limit {
                        max: size(text)?,
                        age,
                    };
                    keep.each.push(((*store).to_owned(), limit));
                }
                _ => return Err(wrong("keep STORE max SIZE [for AGE], or total SIZE")),
            }
        }
        Ok(keep)
    }

    /// How the store in the directory `name` is kept.
    #[must_use]
    pub fn of(&self, name: &str) -> Limit {
        self.each
            .iter()
            .find(|(store, _)| glob(store.as_bytes(), name.as_bytes()))
            .map_or(
                Limit {
                    max: EACH,
                    age: None,
                },
                |&(_, limit)| limit,
            )
    }

    /// Remove what is past its limits in every store under `root`. The
    /// segments removed, as `STORE/FILE`.
    #[must_use]
    pub fn trim(&self, root: &Path) -> Vec<String> {
        let mut stores: Vec<String> = fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .collect();
        stores.sort();
        let mut kept = Vec::new();
        for store in &stores {
            let all = segments(&[root.join(store)]);
            let newest = all.len().saturating_sub(1);
            for (at, segment) in all.iter().enumerate() {
                let Some(header) = segment.header() else {
                    continue;
                };
                kept.push(Kept {
                    class: store.clone(),
                    name: format!("{store}/{}", segment.name),
                    created_us: header.created_us,
                    size: segment.size(),
                    // The one written, and the newest of a store that is not.
                    active: at == newest || segment.summary().is_none(),
                });
            }
        }
        let classes: Vec<Class> = stores
            .into_iter()
            .map(|name| {
                let limit = self.of(&name);
                Class {
                    name,
                    filter: None,
                    keep_us: limit.age,
                    max_bytes: Some(limit.max),
                    ram_only: false,
                }
            })
            .collect();
        let mut removed = vacuum(&classes, &kept, now_us(), self.total);
        // The summary goes first: a segment without one is only read slower.
        removed.retain(|name| {
            let path = root.join(name);
            let mut summary = path.as_os_str().to_owned();
            summary.push(".sum");
            let _ = fs::remove_file(summary);
            fs::remove_file(path).is_ok()
        });
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::{Keep, Limit};
    use crate::store::{Writer, segments};
    use ferrix_lode_core::record::Record;

    #[test]
    fn keep_conf_says_how_each_store_is_kept() {
        let keep = Keep::parse(
            "# mine\nkeep host-demo* max 500M for 1y # the demo\nkeep * max 2G\ntotal 3G\n",
        )
        .unwrap();
        let demo = keep.of("host-demo.example.org");
        assert_eq!((demo.max, demo.age), (500 << 20, Some(31_557_600_000_000)));
        assert_eq!(keep.of("other").max, 2 << 30);
        assert_eq!(Keep::default().of("any").max, 1 << 30);
        let small = Limit {
            max: 8 << 20,
            age: None,
        };
        assert_eq!(
            (small.segment(), keep.of("other").segment()),
            (1 << 20, 16 << 20)
        );
        for bad in [
            "keep * max 0",
            "keep *",
            "keep * max 1G for ever",
            "total much",
            "x",
        ] {
            assert!(
                Keep::parse(bad).unwrap_err().starts_with("line 1: "),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_full_store_loses_its_oldest_segment_and_never_grows_past_its_size() {
        let root = std::env::temp_dir().join(format!("lode-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let keep = Keep::parse("keep small max 1M\n").unwrap();
        let limit = keep.of("small");
        let mut seqs = [0_u64; 2];
        let mut fill = |at: usize, store: &str, records: u64| {
            let mut writer = Writer::open(&root.join(store), [0; 16]).unwrap();
            writer.limit(keep.of(store).segment());
            for _ in 0..records {
                seqs[at] += 1;
                let mut record = Record::new(6, seqs[at] * 1_000_000, 0);
                record.seqnum = seqs[at];
                // Nothing that packs well: the size is the size.
                let mut noise = seqs[at].wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let bytes: Vec<u8> = (0..4096)
                    .map(|_| {
                        noise ^= noise << 13;
                        noise ^= noise >> 7;
                        noise ^= noise << 17;
                        noise.to_le_bytes()[0]
                    })
                    .collect();
                record.push("MESSAGE", &bytes);
                writer.append(&[record], "h").unwrap();
                if writer.take_sealed() {
                    let _ = keep.trim(&root);
                }
            }
        };
        fill(1, "other", 100);
        fill(0, "small", 1000);
        let size: u64 = segments(&[root.join("small")])
            .iter()
            .map(|s| s.size())
            .sum();
        assert!(size <= limit.max + limit.segment(), "{size}");
        assert!(size > limit.max / 2, "{size}");
        // What is left is the newest, whole; the other store is as it was.
        let left: Vec<u64> = segments(&[root.join("small")])
            .iter()
            .flat_map(|segment| segment.records())
            .map(|record| record.seqnum)
            .collect();
        assert_eq!(left.last(), Some(&1000));
        assert!(left.windows(2).all(|two| two[1] == two[0] + 1));
        let other: usize = segments(&[root.join("other")])
            .iter()
            .map(|segment| segment.records().len())
            .sum();
        assert_eq!(other, 100);
        // All of them together are kept to the total, the oldest first.
        let keep = Keep::parse("total 1M\n").unwrap();
        let removed = keep.trim(&root);
        assert!(
            removed.iter().all(|name| name.starts_with("small/")),
            "{removed:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
