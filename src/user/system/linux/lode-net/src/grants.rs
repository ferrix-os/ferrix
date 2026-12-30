//! Who may send: each program of this machine by a token of its own, which
//! `lode-receive grant NAME` makes and says once (`docs/LOGGING.md` §10.5).
//!
//! OpenTelemetry has no accounts. What its senders have is headers, and
//! `Authorization: Bearer TOKEN` is the one everybody means by it:
//! `OTEL_EXPORTER_OTLP_HEADERS="Authorization=Bearer%20TOKEN"`.
//!
//! `grants.conf`, beside the other rules and readable by its owner alone, has a
//! line a grant. What is kept of a token is its SHA-256: it is 256 random bits,
//! so nothing is found by trying, and the file read gives no token away.
//!
//! ```text
//! grant shop sha256=9f86... store=shop limit=67108864 made=2026-12-30
//! ```
//!
//! A grant's records go into its store and no other, whatever machine they say
//! they are of, and each has the grant's name in `_LODE_SENDER`, a field no
//! sender can write. A grant that sent more than its limit within an hour is
//! told to try again later, which OTLP's senders do.
//!
//! This tells programs apart; it is no wall inside one account. A program that
//! runs as the user who keeps the stores can read another's token where that
//! one keeps it, and the stores too.

use std::collections::HashMap;
use std::path::Path;

use ferrix_lode_core::retention::size_bytes;
use sha2::{Digest as _, Sha256};

/// The grants' file.
pub const FILE: &str = "grants.conf";
/// What a token begins with, so that one found somewhere is known for what it is.
const PREFIX: &str = "lode_";
/// What a grant may send within an hour, unless told otherwise.
pub const LIMIT: u64 = 64 << 20;
/// An hour, in microseconds.
const HOUR_US: u64 = 3_600_000_000;

/// A program that may send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Its name.
    pub name: String,
    /// Its token's SHA-256, in hexadecimal.
    digest: String,
    /// The store its records go into: `host-<store>`.
    pub store: String,
    /// How many bytes it may send within an hour.
    pub limit: u64,
    /// The day it was made.
    pub made: String,
}

/// Every grant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants(Vec<Grant>);

/// Whether `name` can be a grant's or a store's: letters, digits, `-` and `.`,
/// at most 64, and no `.` first.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

/// `token`'s SHA-256, in hexadecimal.
fn digest(token: &str) -> String {
    Sha256::digest(token)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Grants {
    /// Read a `grants.conf`.
    ///
    /// # Errors
    ///
    /// The first line that does not read: then nobody is let in by it, since a
    /// line that was to take a right away might be the one.
    pub fn parse(text: &str) -> Result<Grants, String> {
        let mut grants: Vec<Grant> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let wrong = |why: &str| format!("line {}: {why}", index + 1);
            let mut words = line.split_whitespace();
            let (Some("grant"), Some(name)) = (words.next(), words.next()) else {
                return Err(wrong("grant NAME sha256=... store=... limit=... made=..."));
            };
            let mut grant = Grant {
                name: name.to_owned(),
                digest: String::new(),
                store: name.to_owned(),
                limit: LIMIT,
                made: String::new(),
            };
            for word in words {
                match word.split_once('=') {
                    Some(("sha256", value)) => value.clone_into(&mut grant.digest),
                    Some(("store", value)) => value.clone_into(&mut grant.store),
                    Some(("limit", value)) => {
                        grant.limit = size_bytes(value).ok_or_else(|| wrong("limit=SIZE"))?;
                    }
                    Some(("made", value)) => value.clone_into(&mut grant.made),
                    _ => return Err(wrong("not sha256=, store=, limit= or made=")),
                }
            }
            if !is_name(&grant.name) || !is_name(&grant.store) {
                return Err(wrong("a name is letters, digits, `-` and `.`"));
            }
            if grant.digest.len() != 64 || !grant.digest.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(wrong("no sha256"));
            }
            if grants.iter().any(|each| each.name == grant.name) {
                return Err(wrong("a second grant of that name"));
            }
            grants.push(grant);
        }
        Ok(Grants(grants))
    }

    /// The file for these.
    #[must_use]
    pub fn written(&self) -> String {
        let mut text = String::from(
            "# The programs that may send to lode-receive on this machine, by `lode-receive\n\
             # grant NAME` and `revoke NAME`. No token is here, only its SHA-256.\n",
        );
        for each in &self.0 {
            text.push_str(&format!(
                "grant {} sha256={} store={} limit={} made={}\n",
                each.name, each.digest, each.store, each.limit, each.made
            ));
        }
        text
    }

    /// Each of them.
    #[must_use]
    pub fn all(&self) -> &[Grant] {
        &self.0
    }

    /// Let `name` send into `store`: the token, which is said only here.
    ///
    /// # Errors
    ///
    /// A name that is none or has a grant, or no random numbers.
    pub fn add(
        &mut self,
        name: &str,
        store: &str,
        limit: u64,
        made: &str,
    ) -> Result<String, String> {
        if !is_name(name) || !is_name(store) {
            return Err(String::from(
                "a name is letters, digits, `-` and `.`, at most 64",
            ));
        }
        if self.0.iter().any(|each| each.name == name) {
            return Err(format!("{name} has a grant; `revoke {name}` first"));
        }
        let mut bytes = [0; 32];
        crate::random::fill(&mut bytes).map_err(|error| error.to_string())?;
        let mut token = String::from(PREFIX);
        for byte in bytes {
            token.push_str(&format!("{byte:02x}"));
        }
        self.0.push(Grant {
            name: name.to_owned(),
            digest: digest(&token),
            store: store.to_owned(),
            limit,
            made: made.to_owned(),
        });
        Ok(token)
    }

    /// Let `name` send no more; whether it could.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|each| each.name != name);
        self.0.len() < before
    }

    /// The grant of the token in an `Authorization` header's value.
    #[must_use]
    pub fn of(&self, authorization: &str) -> Option<&Grant> {
        let (scheme, token) = authorization.trim().split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        // Compared by their digests: how far two agree says nothing of a token.
        let digest = digest(token.trim());
        self.0.iter().find(|each| each.digest == digest)
    }
}

/// Read the grants in the directory `rules`.
///
/// # Errors
///
/// A file others may read or that does not read.
pub fn read(rules: &Path) -> Result<Grants, String> {
    let path = rules.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    Grants::parse(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// Write `grants` in the directory `rules`, for its owner alone.
///
/// # Errors
///
/// A write that failed.
pub fn write(rules: &Path, grants: &Grants) -> Result<(), String> {
    std::fs::create_dir_all(rules).map_err(|error| format!("{}: {error}", rules.display()))?;
    crate::pki::write_private(&rules.join(FILE), grants.written().as_bytes())
}

/// What each grant sent within the hour it is in.
#[derive(Debug, Default)]
pub struct Spent(HashMap<String, (u64, u64)>);

impl Spent {
    /// Count `bytes` of `grant`'s at `now_us`; the seconds to wait when that is
    /// more than it may.
    pub fn add(&mut self, grant: &Grant, bytes: u64, now_us: u64) -> Result<(), u64> {
        let (since, sent) = self.0.entry(grant.name.clone()).or_insert((now_us, 0));
        if now_us.saturating_sub(*since) >= HOUR_US {
            (*since, *sent) = (now_us, 0);
        }
        // One larger than the limit is let through at an hour's beginning, or it
        // would be tried for ever.
        if *sent > 0 && sent.saturating_add(bytes) > grant.limit {
            return Err((since.saturating_add(HOUR_US).saturating_sub(now_us)) / 1_000_000 + 1);
        }
        *sent = sent.saturating_add(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Grants, HOUR_US, LIMIT, Spent};

    #[test]
    fn a_token_is_said_once_and_lets_its_program_in() {
        let mut grants = Grants::default();
        let shop = grants.add("shop", "shop", LIMIT, "2026-12-30").unwrap();
        let demo = grants
            .add("demo", "demo.example", 1000, "2026-12-30")
            .unwrap();
        assert!(shop.starts_with("lode_") && shop.len() == 69 && shop != demo);
        let text = grants.written();
        assert!(!text.contains(&shop) && !text.contains(&shop[5..]));
        let read = Grants::parse(&text).unwrap();
        assert_eq!(read, grants);
        assert_eq!(read.of(&format!("Bearer {shop}")).unwrap().name, "shop");
        assert_eq!(
            read.of(&format!("bearer  {demo} ")).unwrap().store,
            "demo.example"
        );
        for wrong in [
            String::new(),
            shop.clone(),
            format!("Basic {shop}"),
            format!("Bearer {}", &shop[..68]),
            format!("Bearer {}", shop.to_uppercase()),
            "Bearer ".to_owned(),
        ] {
            assert_eq!(read.of(&wrong), None, "{wrong}");
        }
        assert!(
            grants
                .add("shop", "x", LIMIT, "")
                .unwrap_err()
                .contains("revoke")
        );
        for name in ["", "../up", "a b", ".x", "a/b", "a=b"] {
            assert!(grants.add(name, "x", LIMIT, "").is_err(), "{name}");
            assert!(grants.add("y", name, LIMIT, "").is_err(), "{name}");
        }
        assert!(grants.remove("shop") && !grants.remove("shop"));
        assert_eq!(grants.of(&format!("Bearer {shop}")), None);
        // A file that does not read lets nobody in: it is an error, not a part.
        let line = text.lines().last().unwrap();
        for bad in [
            format!("{line}\n{line}"),
            format!("{line} more"),
            "grant x".to_owned(),
            "allow all".to_owned(),
            line.replace("store=demo.example", "store=../../x"),
        ] {
            assert!(Grants::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_grant_sends_no_more_than_its_limit_within_an_hour() {
        let mut grants = Grants::default();
        let _ = grants.add("a", "a", 100, "").unwrap();
        let _ = grants.add("b", "b", 100, "").unwrap();
        let [a, b] = grants.all() else { panic!() };
        let mut spent = Spent::default();
        assert_eq!(spent.add(a, 60, 0), Ok(()));
        assert_eq!(spent.add(a, 40, 1), Ok(()));
        assert_eq!(spent.add(a, 1, HOUR_US / 2), Err(1801));
        assert_eq!(spent.add(b, 1, 2), Ok(()), "another's is its own");
        assert_eq!(
            spent.add(a, 1000, HOUR_US),
            Ok(()),
            "never larger than is ever taken"
        );
        assert!(spent.add(a, 1, HOUR_US + 1).is_err());
    }
}
