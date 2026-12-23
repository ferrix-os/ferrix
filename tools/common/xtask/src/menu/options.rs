//! What there is to choose: the flags, the boot options and the image keys,
//! as `build-flags.toml` declares them, and the profiles they start from.

use crate::flags::{self, FlagFile, Profile, Value};
use crate::{Error, Result};

/// A boot option a person may set.
#[derive(Debug, Clone)]
pub(super) struct BootOption {
    /// Its name, as the kernel's command line has it.
    pub(super) name: String,
    /// The words it takes; none for a bare word, which is there or not.
    pub(super) values: Vec<String>,
    /// Whether it takes any one word (`*`), beside those of `values`.
    pub(super) any: bool,
    /// What it does.
    pub(super) why: String,
}

/// A flag's reason, and an image key's.
#[derive(Debug, Clone)]
pub(super) struct Reason {
    /// The flag's name, or the key's.
    pub(super) name: String,
    /// What it chooses.
    pub(super) why: String,
}

/// Everything there is to choose from.
#[derive(Debug, Clone)]
pub(super) struct Options {
    /// The flags and their values.
    pub(super) file: FlagFile,
    /// The flags' reasons.
    pub(super) flags: Vec<Reason>,
    /// The boot options a person may set: every one but the checks' own.
    pub(super) boot: Vec<BootOption>,
    /// The image keys, which a profile sets and no `--set` changes.
    pub(super) image: Vec<Reason>,
    /// The profiles.
    pub(super) profiles: Vec<Profile>,
}

impl Options {
    /// Read them from the tree.
    pub(super) fn load() -> Result<Options> {
        let path = flags::flag_file();
        let text = std::fs::read_to_string(&path)
            .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
        let root = flags::toml::parse(&path.display().to_string(), &text)?;
        let profiles = flags::profile_names()?
            .iter()
            .map(|name| Profile::load(name))
            .collect::<Result<Vec<_>>>()?;
        Ok(Options {
            file: FlagFile::load()?,
            flags: reasons(&root, "flags"),
            boot: boot_options(&root),
            image: reasons(&root, "image_keys"),
            profiles,
        })
    }

    /// The profile called `name`.
    pub(super) fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.name == name)
    }

    /// The boot option called `name`.
    pub(super) fn boot_option(&self, name: &str) -> Option<&BootOption> {
        self.boot.iter().find(|option| option.name == name)
    }
}

/// The `why` of an entry, or nothing where it has none.
fn why(entry: &Value) -> String {
    entry
        .get("why")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The entries of the table `key`, each with its reason.
fn reasons(root: &Value, key: &str) -> Vec<Reason> {
    root.get(key)
        .map(Value::entries)
        .unwrap_or_default()
        .iter()
        .map(|(name, entry)| Reason {
            name: name.clone(),
            why: why(entry),
        })
        .collect()
}

/// The boot options, without those only a check may give.
fn boot_options(root: &Value) -> Vec<BootOption> {
    let is = |entry: &Value, key: &str| matches!(entry.get(key), Some(Value::Bool(true)));
    root.get("boot_options")
        .map(Value::entries)
        .unwrap_or_default()
        .iter()
        .filter(|(_, entry)| !is(entry, "test_only") && !is(entry, "rows_only"))
        .map(|(name, entry)| {
            let mut values = entry
                .get("values")
                .and_then(Value::strings)
                .unwrap_or_default();
            let any = values.iter().any(|value| value == "*");
            values.retain(|value| value != "*");
            BootOption {
                name: name.clone(),
                values,
                any,
                why: why(entry),
            }
        })
        .collect()
}
