//! The build flags: a kernel profile, and any `--set`, resolved into the
//! `cfg`s the kernel is compiled with (`docs/BUILD-FLAGS.md`).
//!
//! Everything comes from two kinds of file: the flag file,
//! `tools/common/data/build-flags.toml`, which declares every flag, value,
//! level and boot option, and the profile files in
//! `tools/common/data/profiles/`, each of which sets every flag. A build
//! names one profile (`--kernel-profile`, `present` when none is named) and
//! may change single flags with `--set flag=value`; a build that changed any
//! is ad hoc, `profile=none level=none`, and carries no claim (rule 5).
//!
//! **What this resolver is trusted with.** Little: it is a T2 tool, kept so
//! by rule 6. The kernel computes its own `build` boot line from the `cfg`s it
//! was compiled with, and the gate (`tools/common/check/check-boot-line.py`)
//! compares that line with the profile file, read by a parser of its own,
//! never with anything printed here. So a resolver that set the wrong value
//! makes a kernel the gate refuses, not a wrong claim.
//!
//! **How the flags reach the kernel, and only the kernel.** Rule 6 b reads
//! flags in the kernel crate alone, since a library built without a `cfg`
//! would take its other branch without a word. So the flags are not
//! rustflags, which reach every crate: xtask hands the resolved set to the
//! kernel's build script in `FERRIX_BUILD_FLAGS`, and the declared flags and
//! values in `FERRIX_FLAG_VALUES`; the script turns them into
//! `cargo::rustc-cfg=ferrix_<flag>="<value>"` and
//! `cargo::rustc-check-cfg` for the kernel crate alone. The workspace denies
//! `unexpected_cfgs`, so a `cfg` naming an undeclared flag or value fails the
//! kernel's build, and one in any other crate fails that crate's, which has
//! no `ferrix_` cfg declared at all. `mitigations=off` also changes codegen
//! for every crate (the static relocation model), which stays a target
//! rustflag ([`crate::cargo`]).

pub(crate) mod toml;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::paths;
use crate::task::Task;
use crate::{Error, Result};

pub(crate) use self::toml::Value;

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "flags",
    help_at: 195,
    help: &[
        "flags         The build flags --kernel-profile and --set resolve to, the cfgs the kernel is",
        "              compiled with, the build line it will print, and whether it builds today",
    ],
    run: |_, _| command(),
}];

/// The profile a build names when it names none: today's reference
/// configuration (BF1).
pub(crate) const DEFAULT_PROFILE: &str = "present";

/// Where the flag file is.
pub(crate) fn flag_file() -> PathBuf {
    paths::workspace_root().join("tools/common/data/build-flags.toml")
}

/// Where the profile files are.
pub(crate) fn profile_dir() -> PathBuf {
    paths::workspace_root().join("tools/common/data/profiles")
}

/// Whether a value's code is in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Built {
    /// It is, and the value builds.
    Yes,
    /// It builds today's code of a stricter value in its place: only at
    /// level `none`.
    StandIn,
    /// Partly: only in an ad-hoc build at level `none`, with no value in its
    /// place (M5-LIFT.md, ledger 5714 (18)), so a certified profile that names
    /// it stays "not yet buildable" until its own review changes this.
    AdHoc,
    /// Not yet: refused, naming the stage it lands at.
    No,
}

/// One value of a flag, as the flag file declares it.
#[derive(Debug, Clone)]
pub(crate) struct FlagValue {
    /// Its name.
    pub(crate) name: String,
    /// The levels it allows.
    pub(crate) allows: Vec<String>,
    /// Where its code is or will be.
    pub(crate) lands: String,
    /// Whether it builds.
    pub(crate) built: Built,
    /// The architectures it is built on, when not all of them (ledger 7011 B.1). A
    /// profile's build names the value and the architecture when refused.
    pub(crate) built_on: Option<Vec<String>>,
    /// For a stand-in, the value whose code it builds.
    pub(crate) stands_in: Option<String>,
    /// `flag=value`s it requires.
    pub(crate) requires: Vec<(String, String)>,
    /// `flag=value`s it conflicts with.
    pub(crate) conflicts: Vec<(String, String)>,
    /// Refused on every architecture the build's profile claims, an ad-hoc build of it
    /// included (`outside_claims`, ledger 11394 K1); such a value allows `none` alone.
    pub(crate) outside_claims: bool,
    /// The profiles whose builds may have it, ad-hoc ones included (`only_in`); a build
    /// with no `--kernel-profile` is `present`'s.
    pub(crate) only_in: Option<Vec<String>>,
}

/// One flag.
#[derive(Debug, Clone)]
pub(crate) struct Flag {
    /// Its name: the `cfg` is `ferrix_<name>`.
    pub(crate) name: String,
    /// Its values, in the file's order.
    pub(crate) values: Vec<FlagValue>,
}

impl Flag {
    /// The value called `name`.
    pub(crate) fn value(&self, name: &str) -> Option<&FlagValue> {
        self.values.iter().find(|value| value.name == name)
    }
}

/// The flag file.
#[derive(Debug, Clone)]
pub(crate) struct FlagFile {
    /// The flags, in the order the boot line names them.
    pub(crate) flags: Vec<Flag>,
    /// The levels' names.
    pub(crate) levels: Vec<String>,
}

impl FlagFile {
    /// Read and check the flag file.
    pub(crate) fn load() -> Result<FlagFile> {
        let path = flag_file();
        let root = read_toml(&path)?;
        let levels: Vec<String> = root
            .get("levels")
            .map(|levels| {
                levels
                    .entries()
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        if levels.is_empty() {
            return Err(Error::new(format!("{} declares no levels", path.display())));
        }
        let mut flags = Vec::new();
        for (name, table) in root.get("flags").map(Value::entries).unwrap_or_default() {
            flags.push(flag(name, table, &levels)?);
        }
        if flags.is_empty() {
            return Err(Error::new(format!("{} declares no flags", path.display())));
        }
        Ok(FlagFile { flags, levels })
    }

    /// The flag called `name`.
    pub(crate) fn flag(&self, name: &str) -> Option<&Flag> {
        self.flags.iter().find(|flag| flag.name == name)
    }
}

/// A flag's table from the flag file.
fn flag(name: &str, table: &Value, levels: &[String]) -> Result<Flag> {
    let what = |why: &str| Error::new(format!("build-flags.toml: flag {name}: {why}"));
    check_word(name).map_err(|why| what(&why))?;
    let mut values = Vec::new();
    for (value, entry) in table.get("values").map(Value::entries).unwrap_or_default() {
        check_word(value).map_err(|why| what(&why))?;
        let strings = |key: &str| entry.get(key).and_then(Value::strings).unwrap_or_default();
        let allows = strings("allows");
        if let Some(unknown) = allows.iter().find(|level| !levels.contains(level)) {
            return Err(what(&format!(
                "{value} allows an undeclared level `{unknown}`"
            )));
        }
        let built = match entry.get("built").and_then(Value::as_str) {
            Some("yes") => Built::Yes,
            Some("stand-in") => Built::StandIn,
            Some("adhoc") => Built::AdHoc,
            Some("no") => Built::No,
            _ => {
                return Err(what(&format!(
                    "{value}: `built` is yes, stand-in, adhoc or no"
                )));
            }
        };
        let pairs = |key: &str| -> Result<Vec<(String, String)>> {
            strings(key).iter().map(|pair| assignment(pair)).collect()
        };
        let outside_claims = matches!(entry.get("outside_claims"), Some(Value::Bool(true)));
        if outside_claims && allows != ["none"] {
            return Err(what(&format!(
                "{value} is `outside_claims` and so allows `none` alone"
            )));
        }
        values.push(FlagValue {
            name: value.clone(),
            allows,
            lands: entry
                .get("lands")
                .and_then(Value::as_str)
                .ok_or_else(|| what(&format!("{value} names no `lands`")))?
                .to_owned(),
            built,
            built_on: entry.get("built_on").and_then(Value::strings),
            stands_in: entry
                .get("stands_in")
                .and_then(Value::as_str)
                .map(str::to_owned),
            requires: pairs("requires")?,
            conflicts: pairs("conflicts")?,
            outside_claims,
            only_in: entry.get("only_in").and_then(Value::strings),
        });
    }
    if values.len() < 2 {
        return Err(what("a flag has two values at least"));
    }
    Ok(Flag {
        name: name.to_owned(),
        values,
    })
}

/// `flag=value`, split.
pub(crate) fn assignment(text: &str) -> Result<(String, String)> {
    let (flag, value) = text
        .split_once('=')
        .ok_or_else(|| Error::new(format!("`{text}` is not flag=value")))?;
    Ok((flag.trim().to_owned(), value.trim().to_owned()))
}

/// A flag's or value's name: what a `cfg` and the boot line can carry.
fn check_word(word: &str) -> std::result::Result<(), String> {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        Ok(())
    } else {
        Err(format!("`{word}` is not lower case, digits and `_`"))
    }
}

/// Read a TOML file.
fn read_toml(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
    toml::parse(&path.display().to_string(), &text)
}

/// The profiles there are, by name, sorted.
pub(crate) fn profile_names() -> Result<Vec<String>> {
    let dir = profile_dir();
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir)
        .map_err(|error| Error::new(format!("reading {}: {error}", dir.display())))?
    {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "toml")
            && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        {
            names.push(stem.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// A profile file.
#[derive(Debug, Clone)]
pub(crate) struct Profile {
    /// Its name.
    pub(crate) name: String,
    /// Its level.
    pub(crate) level: String,
    /// The level it is judged at while it carries `level = "none"` (ledger 7011 LV.1):
    /// its values are held to this, and M7 changes `level` to it.
    pub(crate) target_level: Option<String>,
    /// Its flags' values, as the file lists them.
    pub(crate) values: Vec<(String, String)>,
    /// The `flag=value`s it uses below its level by a dated exception.
    pub(crate) exceptions: Vec<(String, String)>,
    /// Its image keys (`image = { .. }`), in the file's order: what the
    /// image carries beside the kernel (docs/BUILD-FLAGS.md §3, "Not flags").
    pub(crate) image: Vec<(String, String)>,
    /// The QEMU processor model its rows boot on, by architecture (`qemu_cpu`),
    /// where it names one (ledger 10522 (D) 1).
    pub(crate) qemu_cpu: Vec<(String, String)>,
    /// The boot options it permits (`[boot_options]`), each with its values: `*`
    /// for any one word, `true` for a bare word (`crate::boot_options`).
    pub(crate) boot_options: Vec<(String, Vec<String>)>,
    /// The architectures its claim names (`claim_architectures`).
    pub(crate) claim_architectures: Vec<String>,
}

impl Profile {
    /// Read the profile called `name`.
    pub(crate) fn load(name: &str) -> Result<Profile> {
        check_word(name).map_err(|why| Error::new(format!("--kernel-profile {name}: {why}")))?;
        let path = profile_dir().join(format!("{name}.toml"));
        if !path.is_file() {
            return Err(Error::new(format!(
                "no kernel profile `{name}`: the profiles are {}",
                profile_names()?.join(", ")
            )));
        }
        let root = read_toml(&path)?;
        let what = |why: &str| Error::new(format!("{}: {why}", path.display()));
        if root.get("profile").and_then(Value::as_str) != Some(name) {
            return Err(what("its `profile` is not its file's name"));
        }
        let level = root
            .get("level")
            .and_then(Value::as_str)
            .ok_or_else(|| what("it names no level"))?
            .to_owned();
        let target_level = root
            .get("target_level")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if target_level.is_some() && level != "none" {
            return Err(what(
                "only a profile at level `none` names a `target_level`",
            ));
        }
        let mut values = Vec::new();
        for (flag, value) in root.get("flags").map(Value::entries).unwrap_or_default() {
            let value = value
                .as_str()
                .ok_or_else(|| what(&format!("flag {flag} is not a string")))?;
            values.push((flag.clone(), value.to_owned()));
        }
        let mut exceptions = Vec::new();
        if let Some(Value::Array(items)) = root.get("exceptions") {
            for item in items {
                let field = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
                match (field("flag"), field("value")) {
                    (Some(flag), Some(value)) => exceptions.push((flag, value)),
                    _ => return Err(what("an exception names no flag or value")),
                }
            }
        }
        let mut image = Vec::new();
        for (key, value) in root.get("image").map(Value::entries).unwrap_or_default() {
            let value = value
                .as_str()
                .ok_or_else(|| what(&format!("image key {key} is not a string")))?;
            image.push((key.clone(), value.to_owned()));
        }
        let mut qemu_cpu = Vec::new();
        for (arch, model) in root.get("qemu_cpu").map(Value::entries).unwrap_or_default() {
            if !["x86_64", "aarch64", "armv7a"].contains(&arch.as_str()) {
                return Err(what(&format!(
                    "qemu_cpu names `{arch}`, which is no architecture xtask knows"
                )));
            }
            let model = model
                .as_str()
                .ok_or_else(|| what(&format!("qemu_cpu's {arch} is not a string")))?;
            qemu_cpu.push((arch.clone(), model.to_owned()));
        }
        let mut boot_options = Vec::new();
        for (option, permitted) in root
            .get("boot_options")
            .map(Value::entries)
            .unwrap_or_default()
        {
            // A bare word the profile permits is `true`; an option with values, their list.
            let values = match permitted {
                Value::Bool(true) => vec!["true".to_owned()],
                other => other.strings().ok_or_else(|| {
                    what(&format!(
                        "boot option {option} is neither `true` nor a list of words"
                    ))
                })?,
            };
            boot_options.push((option.clone(), values));
        }
        let claim_architectures = root
            .get("claim_architectures")
            .and_then(Value::strings)
            .unwrap_or_default();
        Ok(Profile {
            name: name.to_owned(),
            level,
            target_level,
            values,
            exceptions,
            image,
            qemu_cpu,
            boot_options,
            claim_architectures,
        })
    }
}

/// A build's flags, resolved.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    /// The profile named, whether or not the build still is it.
    pub(crate) base: String,
    /// `profile=` on the boot line: the profile, or `none` for an ad-hoc
    /// build.
    pub(crate) profile: String,
    /// `level=` on the boot line.
    pub(crate) level: String,
    /// The level its values are held to: `level`, or a profile's `target_level`. `none`
    /// for an ad-hoc build.
    pub(crate) judged: String,
    /// Every flag's value, in the flag file's order.
    pub(crate) values: Vec<(String, String)>,
    /// The `--set`s that changed a value.
    pub(crate) changed: Vec<(String, String)>,
    /// Every flag's declared values, for `--check-cfg`.
    declared: Vec<(String, Vec<String>)>,
}

impl Resolved {
    /// The value of `flag`.
    pub(crate) fn value(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(name, _)| name == flag)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the kernel is built without its side-channel defences.
    pub(crate) fn mitigations_off(&self) -> bool {
        self.value("mitigations") == Some("off")
    }

    /// `FERRIX_BUILD_FLAGS`: the `cfg`s, as `name=value` words.
    pub(crate) fn cfg_words(&self) -> String {
        let mut words = vec![
            format!("profile={}", self.profile),
            format!("level={}", self.level),
        ];
        words.extend(
            self.values
                .iter()
                .map(|(flag, value)| format!("{flag}={value}")),
        );
        words.join(" ")
    }

    /// `FERRIX_FLAG_VALUES`: every declared flag and its values, as
    /// `name=a,b` words, for the kernel build script's `--check-cfg`.
    pub(crate) fn declared_words(&self) -> String {
        self.declared
            .iter()
            .map(|(flag, values)| format!("{flag}={}", values.join(",")))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The `build` line the kernel will print, as this resolver sees it:
    /// for `cargo xtask flags` to show. The gate never reads it.
    pub(crate) fn boot_line(&self) -> String {
        let claim = if self.profile == "none" {
            " ; no claim"
        } else {
            ""
        };
        format!("build    {}{claim}", self.cfg_words())
    }
}

/// Resolve `profile` (or [`DEFAULT_PROFILE`]) with `sets` applied, and check
/// that the result builds.
///
/// # Errors
///
/// A file that does not parse; a profile that does not set every declared
/// flag, or sets one undeclared or to an undeclared value; a `--set` naming
/// either; a value that requires or conflicts with another the build has; a
/// value whose level the profile's level does not allow, outside the
/// profile's dated exceptions; and a value that does not build yet, naming
/// the stage it lands at.
pub(crate) fn resolve(profile: Option<&str>, sets: &[(String, String)]) -> Result<Resolved> {
    let resolved = resolve_unbuilt(profile, sets)?;
    buildable(&resolved)?;
    Ok(resolved)
}

/// [`resolve`] without the last check: whether the result builds today.
pub(crate) fn resolve_unbuilt(
    profile: Option<&str>,
    sets: &[(String, String)],
) -> Result<Resolved> {
    let file = FlagFile::load()?;
    let profile = Profile::load(profile.unwrap_or(DEFAULT_PROFILE))?;
    let mut names = profile_names()?;
    names.push("none".to_owned());
    let mut levels = file.levels.clone();
    if !levels.iter().any(|level| level == "none") {
        levels.push("none".to_owned());
    }
    if !levels.contains(&profile.level) {
        return Err(Error::new(format!(
            "profile {}: level `{}` is not declared",
            profile.name, profile.level
        )));
    }
    if let Some(target) = &profile.target_level
        && (target == "none" || !levels.contains(target))
    {
        return Err(Error::new(format!(
            "profile {}: `target_level` `{target}` is not a declared level above none",
            profile.name
        )));
    }
    let mut values = Vec::new();
    for flag in &file.flags {
        let value = profile
            .values
            .iter()
            .find(|(name, _)| *name == flag.name)
            .map(|(_, value)| value.clone())
            .ok_or_else(|| {
                Error::new(format!(
                    "profile {} does not set the flag {} (rule 4: every flag, explicitly)",
                    profile.name, flag.name
                ))
            })?;
        values.push((flag.name.clone(), value));
    }
    if let Some((stray, _)) = profile
        .values
        .iter()
        .find(|(name, _)| file.flag(name).is_none())
    {
        return Err(Error::new(format!(
            "profile {} sets `{stray}`, which build-flags.toml does not declare",
            profile.name
        )));
    }
    let mut changed = Vec::new();
    for (flag, value) in sets {
        let slot = values
            .iter_mut()
            .find(|(name, _)| name == flag)
            .ok_or_else(|| Error::new(format!("--set {flag}: no such flag")))?;
        if slot.1 != *value {
            slot.1.clone_from(value);
            changed.push((flag.clone(), value.clone()));
        }
    }
    let ad_hoc = !changed.is_empty();
    let resolved = Resolved {
        base: profile.name.clone(),
        profile: if ad_hoc {
            "none".to_owned()
        } else {
            profile.name.clone()
        },
        level: if ad_hoc {
            "none".to_owned()
        } else {
            profile.level.clone()
        },
        judged: if ad_hoc {
            "none".to_owned()
        } else {
            profile
                .target_level
                .clone()
                .unwrap_or_else(|| profile.level.clone())
        },
        values,
        changed,
        declared: declared(&file, names, levels),
    };
    consistent(&file, &profile, &resolved)?;
    Ok(resolved)
}

/// Every flag's declared values, with `profile` and `level` first.
fn declared(
    file: &FlagFile,
    profiles: Vec<String>,
    levels: Vec<String>,
) -> Vec<(String, Vec<String>)> {
    let mut declared = vec![
        ("profile".to_owned(), profiles),
        ("level".to_owned(), levels),
    ];
    declared.extend(file.flags.iter().map(|flag| {
        (
            flag.name.clone(),
            flag.values.iter().map(|value| value.name.clone()).collect(),
        )
    }));
    declared
}

/// Every value declared, its requirements met and its conflicts absent, and
/// allowed at the build's level or by the profile's dated exception.
fn consistent(file: &FlagFile, profile: &Profile, resolved: &Resolved) -> Result<()> {
    let has = |(flag, value): &(String, String)| resolved.value(flag) == Some(value.as_str());
    for (flag, value) in &resolved.values {
        let declared = file
            .flag(flag)
            .and_then(|declared| declared.value(value))
            .ok_or_else(|| {
                Error::new(format!(
                    "{flag}={value} is not declared in build-flags.toml"
                ))
            })?;
        if let Some(missing) = declared.requires.iter().find(|pair| !has(pair)) {
            return Err(Error::new(format!(
                "{flag}={value} requires {}={}",
                missing.0, missing.1
            )));
        }
        if let Some(clash) = declared.conflicts.iter().find(|pair| has(pair)) {
            return Err(Error::new(format!(
                "{flag}={value} conflicts with {}={}",
                clash.0, clash.1
            )));
        }
        let excepted = resolved.profile != "none"
            && profile
                .exceptions
                .iter()
                .any(|(name, excepted)| name == flag && excepted == value);
        if !declared.allows.contains(&resolved.judged) && !excepted {
            return Err(Error::new(format!(
                "{flag}={value} does not allow level {} (it allows {}): profile {} \
                 is refused (BUILD-FLAGS.md rule 3)",
                resolved.judged,
                declared.allows.join(", "),
                resolved.base
            )));
        }
    }
    Ok(())
}

/// Whether every value builds today: built, or a stand-in in a build at
/// level `none`. The refusal names each value's stage (BF8).
fn buildable(resolved: &Resolved) -> Result<()> {
    let file = FlagFile::load()?;
    let mut waiting = Vec::new();
    for (flag, value) in &resolved.values {
        let Some(declared) = file.flag(flag).and_then(|declared| declared.value(value)) else {
            continue;
        };
        match declared.built {
            Built::Yes => {}
            Built::StandIn | Built::AdHoc if resolved.judged == "none" => {}
            Built::AdHoc => waiting.push(format!(
                "{flag}={value} (ad-hoc builds only until its flip's review; lands at {})",
                declared.lands
            )),
            Built::StandIn => waiting.push(format!(
                "{flag}={value} (a stand-in, which a profile at level {} may not carry; lands at {})",
                resolved.judged, declared.lands
            )),
            Built::No => waiting.push(format!("{flag}={value} (lands at {})", declared.lands)),
        }
    }
    if waiting.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{} is not yet buildable: {}",
        if resolved.profile == "none" {
            format!("an ad-hoc build of profile {}", resolved.base)
        } else {
            format!("profile {}", resolved.profile)
        },
        waiting.join(", ")
    )))
}

/// Whether `resolved` builds for `arch`: a value judged above `none` builds only on the
/// architectures its `built_on` names (ledger 7011 B.1).
///
/// # Errors
///
/// Names each value and the architecture.
pub(crate) fn built_for(resolved: &Resolved, arch: &str) -> Result<()> {
    let file = FlagFile::load()?;
    outside_claims_for(&file, resolved, arch)?;
    only_in_for(&file, resolved)?;
    if resolved.judged == "none" {
        return Ok(());
    }
    let mut refused = Vec::new();
    for (flag, value) in &resolved.values {
        let declared = file.flag(flag).and_then(|declared| declared.value(value));
        if let Some(on) = declared.and_then(|declared| declared.built_on.as_ref())
            && !on.iter().any(|built| built == arch)
        {
            refused.push(format!("{flag}={value} (built on {})", on.join(", ")));
        }
    }
    if refused.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "profile {} is not built for {arch}: {}",
        resolved.profile,
        refused.join(", ")
    )))
}

/// A value `outside_claims` names is refused on every architecture of `resolved`'s profile's
/// `claim_architectures`, an ad-hoc build of that profile included (ledger 11394 K1): so the
/// staggered frame builds for x86-64 `max`, whose claim is AArch64's, and for no claimed
/// architecture of any profile.
fn outside_claims_for(file: &FlagFile, resolved: &Resolved, arch: &str) -> Result<()> {
    let marked: Vec<String> = resolved
        .values
        .iter()
        .filter(|(flag, value)| {
            file.flag(flag)
                .and_then(|declared| declared.value(value))
                .is_some_and(|declared| declared.outside_claims)
        })
        .map(|(flag, value)| format!("{flag}={value}"))
        .collect();
    if marked.is_empty() {
        return Ok(());
    }
    let claimed = Profile::load(&resolved.base)?.claim_architectures;
    if claimed.iter().any(|claim| claim == arch) {
        return Err(Error::new(format!(
            "{} is outside every claim and {arch} is in profile {}'s claim_architectures \
             ({}): refused (ledger 11394 K1)",
            marked.join(", "),
            resolved.base,
            claimed.join(", ")
        )));
    }
    Ok(())
}

/// A value with `only_in` is refused in every build of another profile, an ad-hoc one
/// included: `dma_queues=kernel` is `fast`'s, since `max` and `present` meet O.DMA by an IOMMU
/// alone (docs/DMA-MEDIATION.md §11, ledger 12776 Q10).
fn only_in_for(file: &FlagFile, resolved: &Resolved) -> Result<()> {
    for (flag, value) in &resolved.values {
        let declared = file.flag(flag).and_then(|declared| declared.value(value));
        if let Some(only) = declared.and_then(|declared| declared.only_in.as_ref())
            && !only.contains(&resolved.base)
        {
            return Err(Error::new(format!(
                "{flag}={value} is for profile {} alone, and this is a build of {}: refused",
                only.join(", "),
                resolved.base
            )));
        }
    }
    Ok(())
}

/// `--kernel-profile`, if given, and every `--set`.
type Asked = (Option<String>, Vec<(String, String)>);

/// What this run asked for, set once by `main` before anything is built.
static ASKED: OnceLock<Asked> = OnceLock::new();

/// This run's resolution, made the first time a kernel is built.
static RESOLVED: OnceLock<std::result::Result<Resolved, String>> = OnceLock::new();

/// Say what this run asked for. Resolving it waits until a kernel is built,
/// so that a command that builds none never fails on a profile it does not
/// use (`cargo xtask flags --kernel-profile max` shows max, which cannot
/// be built yet).
pub(crate) fn ask(profile: Option<String>, sets: Vec<(String, String)>) {
    let _ = ASKED.set((profile, sets));
}

/// The profile this run named, or the default.
pub(crate) fn asked_profile() -> String {
    ASKED
        .get()
        .and_then(|(profile, _)| profile.clone())
        .unwrap_or_else(|| DEFAULT_PROFILE.to_owned())
}

/// This run's `--set`s.
pub(crate) fn asked_sets() -> Vec<(String, String)> {
    ASKED
        .get()
        .map(|(_, sets)| sets.clone())
        .unwrap_or_default()
}

/// This run's flags, resolved once and checked buildable.
///
/// # Errors
///
/// What [`resolve`] refuses.
pub(crate) fn this_run() -> Result<&'static Resolved> {
    RESOLVED
        .get_or_init(|| {
            resolve(Some(&asked_profile()), &asked_sets()).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| Error::new(error.clone()))
}

/// `cargo xtask flags`: the resolved set for `--kernel-profile` (with any
/// `--set`), what the kernel will be compiled with and the line it will
/// print, and whether it builds today.
pub(crate) fn command() -> Result<()> {
    let resolved = resolve_unbuilt(Some(&asked_profile()), &asked_sets())?;
    let file = FlagFile::load()?;
    println!(
        "profile {} at level {}{}{}",
        resolved.base,
        resolved.level,
        if resolved.judged == resolved.level {
            String::new()
        } else {
            format!(", held to {}", resolved.judged)
        },
        if resolved.profile == "none" {
            " (changed by --set: an ad-hoc build, no claim)"
        } else {
            ""
        }
    );
    for (flag, value) in &resolved.values {
        let declared = file.flag(flag).and_then(|declared| declared.value(value));
        let note = declared.map_or(String::new(), |declared| {
            let built = match declared.built {
                Built::Yes => String::new(),
                Built::StandIn => format!(
                    ", a stand-in for {} until it lands at {}",
                    declared.stands_in.as_deref().unwrap_or("?"),
                    declared.lands
                ),
                Built::AdHoc => format!(", ad-hoc builds only until {}", declared.lands),
                Built::No => format!(", not built until {}", declared.lands),
            };
            format!("allows {}{built}", declared.allows.join(", "))
        });
        let mark = if resolved.changed.iter().any(|(name, _)| name == flag) {
            " (--set)"
        } else {
            ""
        };
        println!("  {flag:<22} {value:<15} {note}{mark}");
    }
    println!("the kernel is compiled with:");
    for word in resolved.cfg_words().split(' ') {
        if let Some((flag, value)) = word.split_once('=') {
            println!("  --cfg ferrix_{flag}=\"{value}\"");
        }
    }
    println!(
        "and prints, computed from those cfgs:\n  {}",
        resolved.boot_line()
    );
    match buildable(&resolved) {
        Ok(()) => println!("buildable today"),
        Err(why) => println!("{why}"),
    }
    Ok(())
}

/// Where every image carries its manifest (docs/BUILD-FLAGS.md §5.1).
pub(crate) const IMAGE_MANIFEST: &str = "etc/ferrix/image-manifest";

/// The flags the image manifest names, after `profile`, `level` and
/// `claim`: those a ring-3 program shows a page for (§5.1).
const MANIFEST_FLAGS: [&str; 1] = ["runtime_settings"];

/// The image manifest of `resolved`, built from `profile` (its base
/// profile, whose image keys an ad-hoc build keeps): `format=1`, the build
/// line's profile and level, whether it carries a claim, the flags of
/// [`MANIFEST_FLAGS`], then every image key, one `key=value` a line
/// (docs/BUILD-FLAGS.md §5.1). `check-boot-line.py` compares it with the
/// profile file on every gated boot.
pub(crate) fn image_manifest(resolved: &Resolved, profile: &Profile) -> String {
    let mut lines = vec![
        "format=1".to_owned(),
        format!("profile={}", resolved.profile),
        format!("level={}", resolved.level),
        format!(
            "claim={}",
            if resolved.profile == "none" {
                "no"
            } else {
                "yes"
            }
        ),
    ];
    for flag in MANIFEST_FLAGS {
        lines.push(format!(
            "{flag}={}",
            resolved.value(flag).unwrap_or("unknown")
        ));
    }
    for (key, value) in &profile.image {
        lines.push(format!("{key}={value}"));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// This run's image manifest, and its `settings_writer` value.
///
/// # Errors
///
/// As [`this_run`] and [`Profile::load`].
pub(crate) fn this_image() -> Result<(String, String)> {
    let resolved = this_run()?;
    let profile = Profile::load(&resolved.base)?;
    let writer = profile
        .image
        .iter()
        .find(|(key, _)| key == "settings_writer")
        .map_or_else(|| "absent".to_owned(), |(_, value)| value.clone());
    Ok((image_manifest(resolved, &profile), writer))
}

/// This run's profile's value of the image key `key`, or `absent` when it
/// names none (docs/BUILD-FLAGS.md §3.1).
///
/// # Errors
///
/// As [`this_run`] and [`Profile::load`].
pub(crate) fn image_value(key: &str) -> Result<String> {
    let resolved = this_run()?;
    let profile = Profile::load(&resolved.base)?;
    Ok(profile
        .image
        .iter()
        .find(|(named, _)| named == key)
        .map_or_else(|| "absent".to_owned(), |(_, value)| value.clone()))
}

#[cfg(test)]
mod tests {
    use super::{
        Built, FlagFile, Profile, buildable, built_for, consistent, resolve, resolve_unbuilt,
    };

    fn set(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(flag, value)| ((*flag).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn max_boots_aarch64_on_a_model_that_reads_csv2_and_fast_on_the_default() {
        // Ledger 10312 J3, 10522 (D) 1: max's stop is keyed on the processor, so its rows
        // boot on QEMU's Neoverse N1; every other profile on xtask's default.
        let max = Profile::load("max").unwrap();
        assert_eq!(
            max.qemu_cpu,
            vec![("aarch64".to_owned(), "neoverse-n1".to_owned())]
        );
        for other in ["fast", "present", "desktop"] {
            assert!(Profile::load(other).unwrap().qemu_cpu.is_empty(), "{other}");
        }
    }

    #[test]
    fn retyped_kernel_memory_needs_the_user_personality() {
        let alone = resolve(None, &set(&[("kernel_memory", "retyped")]));
        assert!(alone.is_err(), "retyped without personality=user");
        let with = resolve(
            None,
            &set(&[
                ("kernel_memory", "retyped"),
                ("personality", "user"),
                ("fs", "lift"),
                ("partition_speculation", "partition"),
                ("restricted_fastpath", "off"),
                ("restricted_window", "off"),
                ("fault_ahead", "off"),
            ]),
        )
        .unwrap();
        assert_eq!(with.value("kernel_memory"), Some("retyped"));
        assert_eq!(with.level, "none");
    }

    #[test]
    fn present_is_the_default_and_builds_with_its_claim() {
        let resolved = resolve(None, &[]).unwrap();
        assert_eq!(resolved.profile, "present");
        assert_eq!(resolved.level, "present");
        assert_eq!(resolved.value("mitigations"), Some("on"));
        assert!(
            resolved
                .cfg_words()
                .starts_with("profile=present level=present personality=kernel")
        );
    }

    #[test]
    fn a_set_that_changes_a_value_is_ad_hoc_and_one_that_does_not_is_not() {
        let off = resolve(None, &set(&[("mitigations", "off")])).unwrap();
        assert_eq!((off.profile.as_str(), off.level.as_str()), ("none", "none"));
        assert!(off.mitigations_off());
        assert!(off.boot_line().ends_with("; no claim"));
        let same = resolve(None, &set(&[("mitigations", "on")])).unwrap();
        assert_eq!(same.profile, "present");
    }

    #[test]
    fn desktop_fast_and_max_build_and_max_on_both_64_bit_architectures() {
        assert_eq!(resolve(Some("desktop"), &[]).unwrap().level, "none");
        // `fast` since its flip (ledger 7363), at no claim until M7 writes its level.
        assert_eq!(resolve(Some("fast"), &[]).unwrap().level, "none");
        // `max` since its flip (ledger 10916), at no claim. It builds on AArch64 and on
        // x86-64; its claim stays AArch64's alone (`claim_architectures`), so x86-64 is a
        // development build. ARMv7-A is refused by name: neither value has code there.
        let max = resolve(Some("max"), &[]).unwrap();
        assert_eq!(max.level, "none");
        assert!(built_for(&max, "aarch64").is_ok());
        assert!(built_for(&max, "x86_64").is_ok());
        let why = built_for(&max, "armv7a").unwrap_err().to_string();
        assert!(
            why.contains("not built for armv7a")
                && why.contains("kernel_memory=retyped")
                && why.contains("schedule=windows"),
            "{why}"
        );
    }

    #[test]
    fn undeclared_and_unbuilt_values_and_requirements_are_refused() {
        assert!(resolve(None, &set(&[("mitigations", "maybe")])).is_err());
        assert!(resolve(None, &set(&[("no_such_flag", "on")])).is_err());
        let why = resolve(None, &set(&[("fs", "server")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("requires personality=user"), "{why}");
        let why = resolve(None, &set(&[("personality", "user")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("requires personality=kernel"), "{why}");
        assert!(resolve(Some("nonesuch"), &[]).is_err());
    }

    #[test]
    fn linux_abi_off_goes_only_with_no_placement_and_carries_no_claim() {
        // Every profile names the Linux ABI on (rule 4: explicitly).
        for profile in ["present", "desktop", "max", "fast"] {
            let resolved = resolve_unbuilt(Some(profile), &[]).unwrap();
            assert_eq!(resolved.value("linux_abi"), Some("on"), "{profile}");
        }
        // Off without its placement, and a placement of none with it on, are
        // refused both ways.
        let why = resolve(None, &set(&[("linux_abi", "off")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("requires personality=none"), "{why}");
        let why = resolve(None, &set(&[("personality", "none")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("requires linux_abi=off"), "{why}");
        // With fs=kernel left as present's, its own rule refuses it.
        let why = resolve(None, &set(&[("linux_abi", "off"), ("personality", "none")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("requires personality=kernel"), "{why}");
        let off = resolve(
            None,
            &set(&[
                ("linux_abi", "off"),
                ("personality", "none"),
                ("fs", "none"),
            ]),
        )
        .unwrap();
        assert_eq!((off.profile.as_str(), off.level.as_str()), ("none", "none"));
        assert!(off.cfg_words().contains(" linux_abi=off"));
        assert!(off.boot_line().ends_with("; no claim"));
    }

    #[test]
    fn board_glue_off_goes_only_without_the_load_in_ring_0_and_carries_no_claim() {
        // Every profile names the board glue on (rule 4: explicitly).
        for profile in ["present", "desktop", "max", "fast"] {
            let resolved = resolve_unbuilt(Some(profile), &[]).unwrap();
            assert_eq!(resolved.value("board_glue"), Some("on"), "{profile}");
        }
        // The load in ring 0 requires the boards' registrations (ledger 9212 Q1.3).
        let why = resolve(None, &set(&[("board_glue", "off")]))
            .unwrap_err()
            .to_string();
        assert!(why.contains("conflicts with personality=kernel"), "{why}");
        let off = resolve(
            None,
            &set(&[
                ("linux_abi", "off"),
                ("personality", "none"),
                ("fs", "none"),
                ("board_glue", "off"),
            ]),
        )
        .unwrap();
        assert_eq!((off.profile.as_str(), off.level.as_str()), ("none", "none"));
        // By word, not by the line's end: flags declared after `frame`
        // (board_watchdog, board_uart) follow it.
        let words = off.cfg_words();
        let words: Vec<&str> = words.split_whitespace().collect();
        assert!(
            words.contains(&"board_glue=off") && words.contains(&"frame=default"),
            "{words:?}"
        );
        assert!(off.boot_line().ends_with("; no claim"));
    }

    /// What `--personality user` sets (M5-LIFT.md §1).
    fn lifted() -> Vec<(String, String)> {
        set(&[
            ("personality", "user"),
            ("fs", "lift"),
            ("partition_speculation", "partition"),
            ("restricted_fastpath", "off"),
            ("restricted_window", "off"),
            ("fault_ahead", "on"),
        ])
    }

    /// What still refuses each profile: `flag=value`s, a list that only shrinks, the
    /// resolver naming each and nothing else (ledger 7011 B.7, for 5714 (18)). When a list
    /// is empty the profile builds, at level none, held to its target.
    const REFUSED: [(&str, &str, &[&str]); 2] = [
        (
            "fast",
            "sc2",
            // Empty since the flip (ledger 7363): `fast` builds, at level none, held to sc2.
            &[],
        ),
        (
            "max",
            "sc4",
            // Empty since the flip of 2026-11-26 (ledger 10916): `max` builds on AArch64, at
            // level none, held to sc4; `exit`, `off` and `off` built since ledger 10144.
            &[],
        ),
    ];

    #[test]
    fn a_profile_is_refused_for_exactly_what_it_waits_on() {
        for (profile, target, refused) in REFUSED {
            let resolved = resolve_unbuilt(Some(profile), &[]).unwrap();
            assert_eq!(resolved.level, "none", "{profile}");
            assert_eq!(resolved.judged, target, "{profile}");
            match resolve(Some(profile), &[]) {
                Ok(_) => assert!(refused.is_empty(), "{profile} builds: shrink REFUSED"),
                Err(why) => {
                    let why = why.to_string();
                    let named: Vec<&str> = why
                        .split_once(": ")
                        .map_or("", |(_, rest)| rest)
                        .split(", ")
                        .filter_map(|one| one.split(' ').next())
                        .filter(|word| word.contains('='))
                        .collect();
                    assert_eq!(named, refused, "{why}");
                }
            }
            // An ad-hoc build from either profile's values builds, at no claim, as it says:
            // `max`'s last unbuilt value, `schedule=windows`, is ad hoc since K9 §4.
            assert!(resolve(Some(profile), &lifted()).is_ok(), "{profile}");
        }
    }

    /// Held to a target, a value still answers to it: a stand-in, or one the target does
    /// not allow, is refused though the profile's `level` is none (ledger 7011 LV.1).
    #[test]
    fn a_profile_held_to_a_target_is_judged_at_the_target() {
        let file = FlagFile::load().unwrap();
        for (profile, target, _) in REFUSED {
            let resolved = resolve_unbuilt(Some(profile), &[]).unwrap();
            assert_eq!(resolved.judged, target);
            let mut held = resolved.clone();
            for (flag, value) in [("program_barrier", "session"), ("mitigations", "off")] {
                held.values
                    .iter_mut()
                    .find(|(name, _)| name == flag)
                    .unwrap()
                    .1 = value.to_owned();
                let loaded = Profile::load(profile).unwrap();
                assert!(consistent(&file, &loaded, &held).is_err(), "{flag}={value}");
                assert!(buildable(&held).is_err(), "{flag}={value}");
            }
        }
    }

    /// `built_on` refuses a profile's build on other architectures, by name, and leaves
    /// an ad-hoc one alone (ledger 7011 B.1).
    #[test]
    fn built_on_refuses_by_architecture_and_only_above_none() {
        let resolved = resolve_unbuilt(Some("fast"), &[]).unwrap();
        let refused = |arch: &str| {
            let why = built_for(&resolved, arch).unwrap_err().to_string();
            assert!(why.contains(&format!("not built for {arch}")), "{why}");
            let named: Vec<String> = why
                .split_once(": ")
                .map_or("", |(_, rest)| rest)
                .split(", ")
                .filter_map(|one| one.split(' ').next())
                .filter(|word| word.contains('='))
                .map(str::to_owned)
                .collect();
            named
        };
        // Each value `fast` flipped, and only those: armv7a is in no claim of
        // `personality=user` (ledger 7016 B.1, 7363 F.2).
        assert_eq!(
            refused("armv7a"),
            [
                "personality=user",
                "fs=server",
                "partition_speculation=partition",
                "restricted_fastpath=on",
                "schedule=edf",
                "fault_ahead=on",
            ]
        );
        // x86-64 since BACKLOG 603's cause was fixed (F-126, ledger 10333 P7): `fast` builds there.
        assert!(built_for(&resolved, "x86_64").is_ok());
        assert!(built_for(&resolved, "aarch64").is_ok());
        let ad_hoc = resolve_unbuilt(None, &lifted()).unwrap();
        assert!(built_for(&ad_hoc, "armv7a").is_ok());
    }

    /// Ledger 11394 K1: `frame=staggered` builds for x86-64 `max`, an ad-hoc build at level
    /// none, and is refused on `max`'s claimed AArch64, on any architecture `present` claims,
    /// and in any profile held above level none; `max` itself keeps `frame=default`.
    #[test]
    fn the_staggered_frame_is_outside_every_claim() {
        let file = FlagFile::load().unwrap();
        let staggered = file
            .flag("frame")
            .and_then(|flag| flag.value("staggered"))
            .unwrap();
        assert!(staggered.outside_claims);
        assert_eq!(staggered.allows, ["none"]);
        let max = resolve(Some("max"), &[]).unwrap();
        assert_eq!(max.value("frame"), Some("default"));
        let dev = resolve(Some("max"), &set(&[("frame", "staggered")])).unwrap();
        assert_eq!(dev.level, "none");
        assert!(built_for(&dev, "x86_64").is_ok());
        let why = built_for(&dev, "aarch64").unwrap_err().to_string();
        assert!(
            why.contains("frame=staggered is outside every claim"),
            "{why}"
        );
        let mut on_present = lifted();
        on_present.push(("schedule".to_owned(), "windows".to_owned()));
        on_present.push(("frame".to_owned(), "staggered".to_owned()));
        let present = resolve(None, &on_present).unwrap();
        for arch in ["x86_64", "aarch64"] {
            assert!(built_for(&present, arch).is_err(), "{arch}");
        }
        // max held to its target, sc4: the value is refused as the profile's own.
        let mut held = resolve_unbuilt(Some("max"), &[]).unwrap();
        held.values
            .iter_mut()
            .find(|(name, _)| name == "frame")
            .unwrap()
            .1 = "staggered".to_owned();
        let loaded = Profile::load("max").unwrap();
        let why = consistent(&file, &loaded, &held).unwrap_err().to_string();
        assert!(
            why.contains("frame=staggered does not allow level sc4"),
            "{why}"
        );
        // Without schedule=windows there is no frame to stagger.
        assert!(resolve(None, &set(&[("frame", "staggered")])).is_err());
    }

    /// `max` and `present` meet O.DMA by an IOMMU alone: no build of theirs, ad hoc or
    /// not, has the kernel hold a queue (ledger 12776 Q10).
    #[test]
    fn a_kernel_held_queue_is_in_no_build_but_fasts() {
        let kernel = set(&[("dma_queues", "kernel")]);
        for profile in ["fast", "max", "present", "desktop"] {
            let own = resolve(Some(profile), &[]).unwrap();
            assert_eq!(own.value("dma_queues"), Some("off"), "{profile}");
            let asked = resolve(Some(profile), &kernel).unwrap();
            let answer = built_for(&asked, "x86_64");
            assert_eq!(answer.is_ok(), profile == "fast", "{profile}: {answer:?}");
        }
        let plain = resolve(None, &kernel).unwrap();
        assert!(built_for(&plain, "x86_64").is_err());
    }

    /// Ledger 5714 (10): `fs=lift` with `personality=user` and no claim; not without.
    #[test]
    fn fs_lift_goes_only_with_the_lift_and_carries_no_claim() {
        let resolved = resolve(None, &lifted()).unwrap();
        assert_eq!(resolved.level, "none");
        assert!(resolve(None, &set(&[("fs", "lift")])).is_err());
        assert!(resolve(None, &set(&[("personality", "user")])).is_err());
    }

    #[test]
    fn a_stand_in_builds_only_without_a_claim() {
        let resolved = resolve(None, &set(&[("program_barrier", "session")])).unwrap();
        assert_eq!(resolved.level, "none");
        let file = FlagFile::load().unwrap();
        for flag in &file.flags {
            for value in &flag.values {
                if value.built == Built::StandIn {
                    let instead = value.stands_in.as_deref().and_then(|name| flag.value(name));
                    assert!(
                        instead.is_some_and(|instead| instead.built == Built::Yes),
                        "{}={} stands in for a value that is built",
                        flag.name,
                        value.name
                    );
                }
            }
        }
    }
}
