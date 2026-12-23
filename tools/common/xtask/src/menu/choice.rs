//! One choice of a profile, its flags and its boot options: what choosing a
//! value changes besides, and the file the choice is kept in.

use std::fmt::Write as _;
use std::path::Path;

use super::options::Options;
use crate::flags::{self, Built, Flag, FlagValue, Resolved, Value};
use crate::{Error, Result, boot_options};

/// The word that is given or not, for a boot option that takes no value.
pub(super) const GIVEN: &str = "true";

/// A choice of everything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    /// The profile it starts from.
    pub(super) profile: String,
    /// Every flag's value, in the flag file's order.
    pub(super) flags: Vec<(String, String)>,
    /// The boot options given, in the order they were: a bare word's value
    /// is [`GIVEN`].
    pub(super) boot: Vec<(String, String)>,
}

impl Choice {
    /// `profile`, with nothing changed.
    pub(super) fn of_profile(options: &Options, profile: &str) -> Result<Choice> {
        let chosen = options.profile(profile).ok_or_else(|| {
            let names: Vec<&str> = options.profiles.iter().map(|p| p.name.as_str()).collect();
            Error::new(format!(
                "no kernel profile `{profile}`: the profiles are {}",
                names.join(", ")
            ))
        })?;
        let mut flags = Vec::new();
        for flag in &options.file.flags {
            let value = chosen
                .values
                .iter()
                .find(|(name, _)| *name == flag.name)
                .ok_or_else(|| {
                    Error::new(format!("profile {profile} does not set {}", flag.name))
                })?;
            flags.push(value.clone());
        }
        Ok(Choice {
            profile: profile.to_owned(),
            flags,
            boot: Vec::new(),
        })
    }

    /// The value of `flag`.
    pub(super) fn flag(&self, flag: &str) -> Option<&str> {
        value_of(&self.flags, flag)
    }

    /// The value given for the boot option `name`, if it is given.
    pub(super) fn boot(&self, name: &str) -> Option<&str> {
        value_of(&self.boot, name)
    }

    /// Give the boot option `name` a value, or take it away.
    pub(super) fn set_boot(&mut self, name: &str, value: Option<&str>) {
        let Some(value) = value else {
            self.boot.retain(|(given, _)| given != name);
            return;
        };
        match self.boot.iter_mut().find(|(given, _)| given == name) {
            Some(slot) => value.clone_into(&mut slot.1),
            None => self.boot.push((name.to_owned(), value.to_owned())),
        }
    }

    /// Give `flag` a value and change as few of the others as its
    /// requirements and conflicts ask for. What else changed.
    ///
    /// # Errors
    ///
    /// No choice of the others goes with it.
    pub(super) fn set_flag(
        &mut self,
        options: &Options,
        flag: &str,
        value: &str,
    ) -> Result<Vec<(String, String)>> {
        let settled = settle(options, self, flag, value).ok_or_else(|| {
            Error::new(format!(
                "{flag}={value} goes with no choice of the other flags"
            ))
        })?;
        let also = settled
            .iter()
            .filter(|(name, now)| name != flag && self.flag(name) != Some(now.as_str()))
            .cloned()
            .collect();
        self.flags = settled;
        Ok(also)
    }

    /// The flags whose value is not the profile's.
    pub(super) fn changed(&self, options: &Options) -> Vec<(String, String)> {
        let Some(profile) = options.profile(&self.profile) else {
            return Vec::new();
        };
        self.flags
            .iter()
            .filter(|pair| !profile.values.contains(pair))
            .cloned()
            .collect()
    }

    /// The build's flags as the resolver every build uses has them.
    pub(super) fn resolved(&self, options: &Options) -> Result<Resolved> {
        flags::resolve(Some(&self.profile), &self.changed(options))
    }

    /// The boot options as the words of a kernel's command line.
    pub(super) fn boot_words(&self) -> Vec<String> {
        self.boot
            .iter()
            .map(|(name, value)| {
                if value == GIVEN {
                    name.clone()
                } else {
                    format!("{name}={value}")
                }
            })
            .collect()
    }

    /// The boot options the profile does not permit.
    pub(super) fn not_permitted(&self, options: &Options) -> Vec<String> {
        options
            .profile(&self.profile)
            .map_or_else(Vec::new, |profile| {
                boot_options::outside(&profile.boot_options, &self.boot_words().join(" "))
            })
    }

    /// The arguments of `cargo xtask` this choice stands for.
    pub(super) fn words(&self, options: &Options) -> Vec<String> {
        let mut words = vec!["--kernel-profile".to_owned(), self.profile.clone()];
        for (flag, value) in self.changed(options) {
            words.extend(["--set".to_owned(), format!("{flag}={value}")]);
        }
        for word in self.boot_words() {
            words.extend(["--kernel-option".to_owned(), word]);
        }
        words
    }

    /// The file's text.
    pub(super) fn text(&self, options: &Options) -> String {
        let mut text = format!(
            "# A kernel chosen with `cargo xtask menuconfig`; build it with\n\
             # `cargo xtask build --kernel-config FILE`. Only what differs from the\n\
             # profile is here (docs/BUILD-FLAGS.md).\n\
             profile = \"{}\"\n\n[flags]\n",
            self.profile
        );
        for (flag, value) in self.changed(options) {
            let _ = writeln!(text, "{flag} = \"{value}\"");
        }
        text.push_str("\n[boot_options]\n");
        for (name, value) in &self.boot {
            let _ = writeln!(text, "\"{name}\" = \"{value}\"");
        }
        text
    }

    /// Keep the choice in `file`.
    pub(super) fn write(&self, options: &Options, file: &Path) -> Result<()> {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::new(format!("making {}: {error}", parent.display())))?;
        }
        std::fs::write(file, self.text(options))
            .map_err(|error| Error::new(format!("writing {}: {error}", file.display())))
    }

    /// The choice kept in `file`.
    pub(super) fn read(options: &Options, file: &Path) -> Result<Choice> {
        let text = std::fs::read_to_string(file)
            .map_err(|error| Error::new(format!("reading {}: {error}", file.display())))?;
        Choice::parse(options, &file.display().to_string(), &text)
    }

    /// The choice `text` holds, named `name` in errors.
    ///
    /// # Errors
    ///
    /// A key, a flag, a value or a boot option there is not, and flags that
    /// do not go together or do not build.
    pub(super) fn parse(options: &Options, name: &str, text: &str) -> Result<Choice> {
        let what = |why: String| Error::new(format!("{name}: {why}"));
        let root = flags::toml::parse(name, text)?;
        for (key, _) in root.entries() {
            if !["profile", "flags", "boot_options"].contains(&key.as_str()) {
                return Err(what(format!("`{key}` is nothing this file holds")));
            }
        }
        let profile = root
            .get("profile")
            .and_then(Value::as_str)
            .ok_or_else(|| what("it names no profile".to_owned()))?;
        let mut choice =
            Choice::of_profile(options, profile).map_err(|why| what(why.to_string()))?;
        for (flag, value) in root.get("flags").map(Value::entries).unwrap_or_default() {
            let slot = choice
                .flags
                .iter_mut()
                .find(|(known, _)| known == flag)
                .ok_or_else(|| what(format!("no flag `{flag}`")))?;
            value
                .as_str()
                .ok_or_else(|| what(format!("{flag}'s value is not a string")))?
                .clone_into(&mut slot.1);
        }
        for (option, value) in root
            .get("boot_options")
            .map(Value::entries)
            .unwrap_or_default()
        {
            let declared = options
                .boot_option(option)
                .ok_or_else(|| what(format!("no boot option `{option}`")))?;
            let value = value
                .as_str()
                .ok_or_else(|| what(format!("{option}'s value is not a string")))?;
            let bare = declared.values.is_empty() && !declared.any;
            let taken = if bare {
                value == GIVEN
            } else {
                declared.values.iter().any(|known| known == value)
                    || (declared.any && is_word(value))
            };
            if !taken {
                return Err(what(format!("{option} does not take `{value}`")));
            }
            choice.set_boot(option, Some(value));
        }
        let _ = choice
            .resolved(options)
            .map_err(|why| what(why.to_string()))?;
        Ok(choice)
    }
}

/// Whether `value` can be one word of a kernel's command line and a string of
/// the file.
pub(super) fn is_word(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"' || c == '\\')
}

/// The value beside `name` in `pairs`.
fn value_of<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, value)| value.as_str())
}

/// Whether a value's code is in the tree, so that a choice may hold it.
pub(super) fn builds(value: &FlagValue) -> bool {
    value.built != Built::No
}

/// Whether two flags' values go together: neither asks for another value of
/// the other's flag, nor conflicts with the one it has.
fn together(one: (&str, &FlagValue), other: (&str, &FlagValue)) -> bool {
    let bears = |(_, asking): (&str, &FlagValue), (flag, value): (&str, &FlagValue)| {
        let met = asking
            .requires
            .iter()
            .all(|(name, wanted)| name != flag || *wanted == value.name);
        let clear = !asking
            .conflicts
            .iter()
            .any(|(name, unwanted)| name == flag && *unwanted == value.name);
        met && clear
    };
    bears(one, other) && bears(other, one)
}

/// Whether a requirement or a conflict, its own or another flag's, bears on
/// `flag`.
fn bound(declared: &[Flag], flag: &Flag) -> bool {
    declared.iter().any(|other| {
        other.values.iter().any(|value| {
            let mut asked = value.requires.iter().chain(&value.conflicts);
            asked.any(|(name, _)| other.name == flag.name || *name == flag.name)
        })
    })
}

/// `choice`'s flags with `flag` at `value` and the fewest others changed that
/// make every requirement met and every conflict absent; none where nothing
/// does.
fn settle(
    options: &Options,
    choice: &Choice,
    flag: &str,
    value: &str,
) -> Option<Vec<(String, String)>> {
    let declared = &options.file.flags;
    let first = options.file.flag(flag)?.value(value)?;
    // The values each other flag may take: the one it has, then the
    // profile's, then the file's order, which has the strictest first.
    let profile = options.profile(&choice.profile);
    let mut open: Vec<(&str, Vec<&FlagValue>)> = Vec::new();
    for other in declared.iter().filter(|other| other.name != flag) {
        let now = choice.flag(&other.name)?;
        let usual = profile.and_then(|profile| value_of(&profile.values, &other.name));
        if !bound(declared, other) {
            // Nothing asks for a value of it, so none is tried but its own.
            open.push((&other.name, vec![other.value(now)?]));
            continue;
        }
        let mut values: Vec<&FlagValue> = other
            .values
            .iter()
            .filter(|value| builds(value) || value.name == now)
            .collect();
        values.sort_by_key(|value| {
            if value.name == now {
                0
            } else if Some(value.name.as_str()) == usual {
                1
            } else {
                2
            }
        });
        open.push((&other.name, values));
    }
    (0..=open.len()).find_map(|changes| {
        let mut taken = vec![(flag, first)];
        search(&open, &mut taken, changes).then(|| {
            declared
                .iter()
                .filter_map(|known| {
                    taken
                        .iter()
                        .find(|(name, _)| *name == known.name)
                        .map(|(_, value)| (known.name.clone(), value.name.clone()))
                })
                .collect()
        })
    })
}

/// Give each flag of `open` a value that goes with those `taken`, at most
/// `changes` of them not their first.
fn search<'a>(
    open: &[(&'a str, Vec<&'a FlagValue>)],
    taken: &mut Vec<(&'a str, &'a FlagValue)>,
    changes: usize,
) -> bool {
    let Some(((flag, values), rest)) = open.split_first() else {
        return true;
    };
    for (at, value) in values.iter().enumerate() {
        let cost = usize::from(at > 0);
        if cost > changes || !taken.iter().all(|other| together(*other, (flag, value))) {
            continue;
        }
        taken.push((flag, value));
        if search(rest, taken, changes - cost) {
            return true;
        }
        let _ = taken.pop();
    }
    false
}

#[cfg(test)]
mod tests;
