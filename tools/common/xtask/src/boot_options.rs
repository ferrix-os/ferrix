//! A row's boot options against its profile's permitted set (ledger 7013 LV.5,
//! 10312 M1-M6, 10522 (C)).
//!
//! Each profile file names, of the registry's boot options, the values it permits
//! (`tools/common/data/profiles/<profile>.toml`, `[boot_options]`). A command run
//! under `--kernel-profile P` (`present` when none is named) writes an image whose
//! command line the kernel reads: `FERRIX/CMDLINE.TXT`, and `FERRIX/DEFAULTS.TXT`
//! after it. Every word of both is judged against P's set as the image is written:
//! an option P does not list, or a value its list does not hold, is outside it (M1).
//!
//! One rule, the same for every profile (10522 (C)):
//!
//! * A word outside the set that the table of exceptions names for this test, this
//!   profile and this architecture is said on a line of its own, with the reason
//!   and what the row then does not show
//!   (`tools/common/data/boot-option-exceptions.toml`, each line reviewed).
//! * Any other word outside the set refuses the image, by name, where the profile's
//!   level is above `none`. At level `none` the image is written and one line names
//!   the words: such a row is not P's row, and counts toward no `built`, no sweep
//!   and no flip (M2, M4).
//! * A word the table's `never` list names for P is excused by no line: an option
//!   that turns a protection P claims off (`ferrix.unisolated` under `fast` or
//!   `max`, M2). A table that excepts one is itself refused.
//!
//! What this does not judge, and what therefore still stands beside it: an ad-hoc
//! build (`--set`, profile `none`), which is no profile's; a word a loader adds at
//! boot (the slot loader's `ferrix.slot.*`), a slot image's own header, a card's
//! `CMDLINE.TXT`, and a line given by `-append` or a device tree's `bootargs`:
//! none of them passes through the two writers of `crate::fat`. The line the
//! kernel prints, `cmdline <words> (from ...)`, holds every source; judging it in
//! the boot's watcher is owed (M1's "every source").

use std::sync::{Mutex, OnceLock};

use crate::flags::{Profile, Value};
use crate::paths::{self, Arch};
use crate::{Error, Result};

/// The table of exceptions, from the workspace's root.
const TABLE: &str = "tools/common/data/boot-option-exceptions.toml";

/// The command this run of xtask carries out, set once at dispatch: the `test`
/// an exception is keyed on.
static COMMAND: OnceLock<String> = OnceLock::new();

/// The words `--kernel-option` gave this run that no image written so far carries, and whether
/// one was written at all.
static OWED: Mutex<(Vec<String>, bool)> = Mutex::new((Vec::new(), false));

/// Name the command this run carries out, and the kernel options it was given.
pub(crate) fn set_command(command: &str, given: &[String]) {
    let _ = COMMAND.set(command.to_owned());
    if let Ok(mut owed) = OWED.lock() {
        *owed = (given.to_vec(), false);
    }
}

/// The words of `owed` that an image's `line` leaves out.
fn left_out(owed: &[String], line: &str) -> Vec<String> {
    owed.iter()
        .filter(|word| {
            !line
                .split_whitespace()
                .any(|carried| carried == word.as_str())
        })
        .cloned()
        .collect()
}

/// Hold a run that went well to the kernel options it was given. A command that writes its
/// images with a line of its own would otherwise run its row without them and say nothing
/// (ledger 12898, R1). One image that carries a word is enough: a command may write others
/// of its own beside it (`test-shell` does), so this is asked when it has ended.
///
/// # Errors
///
/// Images were written, and a word is in none of them.
pub(crate) fn all_carried() -> Result<()> {
    let (words, written) = OWED
        .lock()
        .map_or_else(|_| Default::default(), |owed| owed.clone());
    if !written || words.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "--kernel-option {}: no image of this command carried it, so what ran is not what was \
         asked for",
        words.join(" ")
    )))
}

/// One line of the table: a word outside `profile`'s set that `tests` may carry on
/// `arch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Exception {
    /// The commands it is for: a name, a name ending in `*` for every command that
    /// starts with what comes before it, or `*` alone for every command.
    pub(crate) tests: Vec<String>,
    /// The profile it is for.
    pub(crate) profile: String,
    /// The architecture it is for, or `*` for every one.
    pub(crate) arch: String,
    /// The word: a bare word, `name=value`, or `name=*` for any value of `name`.
    pub(crate) option: String,
    /// Why the row carries it.
    pub(crate) why: String,
    /// What the row then does not show.
    pub(crate) not_shown: String,
}

/// An option no line may except under `profiles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Never {
    /// The profiles it holds for.
    pub(crate) profiles: Vec<String>,
    /// The option's name.
    pub(crate) option: String,
    /// The protection it turns off.
    pub(crate) why: String,
}

/// The table of exceptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Table {
    /// What is never excepted.
    pub(crate) never: Vec<Never>,
    /// The exceptions, in the file's order.
    pub(crate) exceptions: Vec<Exception>,
}

/// A word's name: what stands before its `=`, or the whole bare word.
fn name_of(word: &str) -> &str {
    word.split_once('=').map_or(word, |(name, _)| name)
}

/// Whether `pattern`, a test's name as the table writes it, names `test`.
fn names_test(pattern: &str, test: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => test.starts_with(prefix),
        None => pattern == test,
    }
}

/// Whether `option`, a word as the table writes it, is `word`.
fn is_word(option: &str, word: &str) -> bool {
    match (option.split_once('='), word.split_once('=')) {
        (Some((name, "*")), Some((given, _))) => name == given,
        _ => option == word,
    }
}

impl Exception {
    /// Whether this line excepts `word` for `test` under `profile` on `arch`.
    fn covers(&self, test: &str, profile: &str, arch: &str, word: &str) -> bool {
        self.profile == profile
            && (self.arch == "*" || self.arch == arch)
            && self.tests.iter().any(|pattern| names_test(pattern, test))
            && is_word(&self.option, word)
    }
}

impl Table {
    /// Parse the table's text, named `name` in errors.
    pub(crate) fn parse(name: &str, text: &str) -> Result<Table> {
        let root = crate::flags::toml::parse(name, text)?;
        let what = |why: &str| Error::new(format!("{name}: {why}"));
        let items = |key: &str| match root.get(key) {
            Some(Value::Array(items)) => Ok(items.as_slice()),
            Some(_) => Err(what(&format!("`{key}` is not an array"))),
            None => Ok(&[][..]),
        };
        let field = |item: &Value, key: &str| {
            item.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| what(&format!("an entry has no `{key}`")))
        };
        let list = |item: &Value, key: &str| {
            item.get(key)
                .and_then(Value::strings)
                .ok_or_else(|| what(&format!("an entry's `{key}` is not a list of words")))
        };
        let mut table = Table::default();
        for item in items("never")? {
            table.never.push(Never {
                profiles: list(item, "profiles")?,
                option: field(item, "option")?,
                why: field(item, "why")?,
            });
        }
        for item in items("exceptions")? {
            table.exceptions.push(Exception {
                tests: list(item, "tests")?,
                profile: field(item, "profile")?,
                arch: field(item, "arch")?,
                option: field(item, "option")?,
                why: field(item, "why")?,
                not_shown: field(item, "not_shown")?,
            });
        }
        Ok(table)
    }

    /// The table in the tree.
    pub(crate) fn load() -> Result<Table> {
        let path = paths::workspace_root().join(TABLE);
        let text = std::fs::read_to_string(&path)
            .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
        Table::parse(TABLE, &text)
    }

    /// Why `word` is never excepted under `profile`, if it is not.
    fn never(&self, profile: &str, word: &str) -> Option<&Never> {
        self.never.iter().find(|never| {
            never.option == name_of(word) && never.profiles.iter().any(|named| named == profile)
        })
    }

    /// The line that excepts `word` for `test` under `profile` on `arch`.
    fn excepted(&self, test: &str, profile: &str, arch: &str, word: &str) -> Option<&Exception> {
        self.exceptions
            .iter()
            .find(|line| line.covers(test, profile, arch, word))
    }

    /// What is wrong with the table itself, against `profiles`: a line with a field
    /// left empty or naming no profile or architecture there is; a line for a word
    /// its profile permits, which would except nothing; a line for a word its
    /// profile is never excused; and a line for every test (`*`) under a profile
    /// held to a certified level it has not reached (`target_level`), whose rows
    /// are each named.
    pub(crate) fn problems(&self, profiles: &[Profile]) -> Vec<String> {
        let mut problems = Vec::new();
        for never in &self.never {
            if never.why.trim().is_empty() || never.profiles.is_empty() {
                problems.push(format!(
                    "never: {} names no profile or no reason",
                    never.option
                ));
            }
            for named in &never.profiles {
                if !profiles.iter().any(|profile| &profile.name == named) {
                    problems.push(format!(
                        "never: {} names `{named}`, which is no profile",
                        never.option
                    ));
                }
            }
        }
        for line in &self.exceptions {
            let said = format!(
                "exception {} for {} under {} on {}",
                line.option,
                line.tests.join(", "),
                line.profile,
                line.arch
            );
            if line.tests.is_empty()
                || line.tests.iter().any(|test| test.trim().is_empty())
                || line.why.trim().is_empty()
                || line.not_shown.trim().is_empty()
            {
                problems.push(format!(
                    "{said}: it names no test, no reason or nothing the row does not show"
                ));
            }
            if !["*", "x86_64", "aarch64", "armv7a"].contains(&line.arch.as_str()) {
                problems.push(format!("{said}: `{}` is no architecture", line.arch));
            }
            let Some(profile) = profiles.iter().find(|profile| profile.name == line.profile) else {
                problems.push(format!("{said}: `{}` is no profile", line.profile));
                continue;
            };
            // `name=*` stands for some value the profile does not permit: with every
            // value permitted there is none.
            let probe = match line.option.split_once('=') {
                Some((name, "*")) => format!("{name}=\u{1}"),
                _ => line.option.clone(),
            };
            let any_value = profile.boot_options.iter().any(|(option, values)| {
                option == name_of(&line.option) && values.iter().any(|value| value == "*")
            });
            if any_value || outside(&profile.boot_options, &probe).is_empty() {
                problems.push(format!(
                    "{said}: {} permits the word, so the line excepts nothing",
                    line.profile
                ));
            }
            if let Some(never) = self.never(&line.profile, &line.option) {
                problems.push(format!(
                    "{said}: {} is never excused under {}: {}",
                    never.option, line.profile, never.why
                ));
            }
            if profile.target_level.is_some() && line.tests.iter().any(|test| test == "*") {
                problems.push(format!(
                    "{said}: a profile held to {} names each row it excepts, never every test",
                    profile.target_level.as_deref().unwrap_or("its target")
                ));
            }
        }
        problems
    }
}

/// The words of `line` outside `permitted`: an option it does not list, or a value
/// its list does not hold (`*` holds any one word; a bare word is permitted only if
/// listed `true`).
pub(crate) fn outside(permitted: &[(String, Vec<String>)], line: &str) -> Vec<String> {
    line.split_whitespace()
        .filter(|word| {
            let (name, value) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (*word, None),
            };
            let Some((_, values)) = permitted.iter().find(|(option, _)| option == name) else {
                return true;
            };
            match value {
                None => !values.iter().any(|allowed| allowed == "true"),
                Some(value) => !values
                    .iter()
                    .any(|allowed| allowed == "*" || (allowed != "true" && allowed == value)),
            }
        })
        .map(str::to_owned)
        .collect()
}

/// What to say of an image `test` writes for `arch` under `profile` whose command
/// line is `line`: a line for each excepted word, then one for the words outside
/// the set that nothing excepts, where the profile's level is `none`.
///
/// # Errors
///
/// A word outside the set that no line excepts, above level `none`.
pub(crate) fn verdict(
    table: &Table,
    profile: &Profile,
    test: &str,
    arch: &str,
    line: &str,
) -> Result<Vec<String>> {
    let mut said = Vec::new();
    let mut refused = Vec::new();
    for word in outside(&profile.boot_options, line) {
        if let Some(never) = table.never(&profile.name, &word) {
            refused.push(format!(
                "{word} (never excused under {}: {})",
                profile.name, never.why
            ));
        } else if let Some(excepted) = table.excepted(test, &profile.name, arch, &word) {
            said.push(format!(
                "  boot option {word}: outside {}'s permitted set, excepted for {test} on {arch} \
                 ({}); this row does not show: {}",
                profile.name, excepted.why, excepted.not_shown
            ));
        } else {
            refused.push(word);
        }
    }
    if refused.is_empty() {
        return Ok(said);
    }
    let named = format!(
        "boot options outside {}'s permitted set, in no exception for {test} on {arch}: {}",
        profile.name,
        refused.join(" ")
    );
    if profile.level == "none" {
        said.push(format!(
            "  {named}: this row is not {}'s row (ledger 10312 M2)",
            profile.name
        ));
        return Ok(said);
    }
    Err(Error::new(format!(
        "{named}: an image above level none carries only what its profile permits, or what \
         {TABLE} excepts for this test, profile and architecture"
    )))
}

/// Judge the command line of an image for `arch`, `cmdline` then `defaults`,
/// against this run's profile, if it has one.
///
/// # Errors
///
/// A word outside the set that nothing excepts, above level `none`; the table or a
/// profile unreadable, or the table breaking its own rules.
pub(crate) fn judge(arch: Arch, cmdline: Option<&str>, defaults: Option<&str>) -> Result<()> {
    let line = format!("{} {}", cmdline.unwrap_or(""), defaults.unwrap_or(""));
    if let Ok(mut owed) = OWED.lock() {
        let words = left_out(&owed.0, &line);
        *owed = (words, true);
    }
    let resolved = crate::flags::this_run()?;
    if resolved.profile == "none" {
        return Ok(());
    }
    if line.trim().is_empty() {
        return Ok(());
    }
    let profile = Profile::load(&resolved.profile)?;
    let table = Table::load()?;
    let mut profiles = Vec::new();
    for name in crate::flags::profile_names()? {
        profiles.push(Profile::load(&name)?);
    }
    if let Some(problem) = table.problems(&profiles).first() {
        return Err(Error::new(format!("{TABLE}: {problem}")));
    }
    let test = COMMAND.get().map_or("", String::as_str);
    for said in verdict(&table, &profile, test, arch.name(), &line)? {
        println!("{said}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_option_is_owed_until_one_image_carries_it() {
        let given = ["ferrix.root=tmpfs".to_owned(), "nosmp".to_owned()];
        assert_eq!(left_out(&given, " "), given);
        assert_eq!(left_out(&given, "ferrix.root=tmpfss"), given);
        let owed = left_out(&given, "ferrix.root=tmpfs quiet");
        assert_eq!(owed, ["nosmp"]);
        // A second image, of the command's own, carries the other alone.
        assert!(left_out(&owed, "nosmp").is_empty());
    }

    fn set(entries: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        entries
            .iter()
            .map(|(option, values)| {
                (
                    (*option).to_owned(),
                    values.iter().map(|value| (*value).to_owned()).collect(),
                )
            })
            .collect()
    }

    fn profile(name: &str, level: &str, target: Option<&str>) -> Profile {
        Profile {
            name: name.to_owned(),
            level: level.to_owned(),
            target_level: target.map(str::to_owned),
            values: Vec::new(),
            exceptions: Vec::new(),
            image: Vec::new(),
            qemu_cpu: Vec::new(),
            boot_options: set(&[
                ("ferrix.checks", &["run"]),
                ("ferrix.init", &["*"]),
                ("ferrix.fbcon", &["true"]),
            ]),
            claim_architectures: Vec::new(),
        }
    }

    const TEXT: &str = r#"
never = [
    { profiles = ["max"], option = "ferrix.unisolated", why = "no device's DMA is held" },
]
exceptions = [
    { tests = ["test-init"], profile = "max", arch = "aarch64", option = "ferrix.devmgr=init", why = "pid 1 starts devmgr", not_shown = "devmgr started by the kernel" },
    { tests = ["test-mce*"], profile = "present", arch = "x86_64", option = "ferrix.mce.poll=*", why = "the poll's period", not_shown = "the default period" },
    { tests = ["*"], profile = "present", arch = "armv7a", option = "ferrix.unisolated", why = "no IOMMU is driven", not_shown = "DMA isolation" },
]
"#;

    fn table() -> Table {
        Table::parse("test", TEXT).unwrap()
    }

    #[test]
    fn a_word_outside_the_set_is_named() {
        let permitted = set(&[
            ("ferrix.checks", &["run"]),
            ("ferrix.init", &["*"]),
            ("console", &["*"]),
        ]);
        assert!(
            outside(
                &permitted,
                "ferrix.checks=run ferrix.init=/sbin/init console=ttyS0"
            )
            .is_empty()
        );
        assert_eq!(
            outside(&permitted, "ferrix.checks=skip"),
            ["ferrix.checks=skip"]
        );
        assert_eq!(
            outside(&permitted, "ferrix.unisolated"),
            ["ferrix.unisolated"]
        );
        assert_eq!(outside(&permitted, "nokaslr ferrix.init=/x"), ["nokaslr"]);
        assert!(outside(&permitted, "").is_empty());
        let bare = set(&[("ferrix.fbcon", &["true"])]);
        assert!(outside(&bare, "ferrix.fbcon").is_empty());
        assert_eq!(outside(&bare, "ferrix.fbcon=1"), ["ferrix.fbcon=1"]);
        assert_eq!(outside(&bare, "ferrix.fbcon=true"), ["ferrix.fbcon=true"]);
    }

    #[test]
    fn an_exception_is_for_its_test_profile_architecture_and_word() {
        let table = table();
        let max = profile("max", "none", Some("sc4"));
        let line = "ferrix.init=/sbin/init ferrix.devmgr=init";
        let said = verdict(&table, &max, "test-init", "aarch64", line).unwrap();
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("excepted for test-init on aarch64"));
        assert!(said[0].contains("does not show: devmgr started by the kernel"));
        // Another test, another architecture, another value, another profile: none excepted.
        for (test, arch, line) in [
            ("test-shell", "aarch64", line),
            ("test-init", "x86_64", line),
            ("test-init", "aarch64", "ferrix.devmgr=kernel"),
        ] {
            let said = verdict(&table, &max, test, arch, line).unwrap();
            assert!(said.iter().any(|said| said.contains("not max's row")));
            assert!(!said.iter().any(|said| said.contains("excepted for")));
        }
        let fast = profile("fast", "none", Some("sc2"));
        let said = verdict(&table, &fast, "test-init", "aarch64", line).unwrap();
        assert!(said.iter().any(|said| said.contains("not fast's row")));
        // A family's name and any value of a word.
        let present = profile("present", "present", None);
        for test in ["test-mce", "test-mce-cmci-off"] {
            assert!(verdict(&table, &present, test, "x86_64", "ferrix.mce.poll=3600").is_ok());
        }
        assert!(verdict(&table, &present, "test-boot", "x86_64", "ferrix.mce.poll=1").is_err());
        // Every test of one architecture.
        assert!(verdict(&table, &present, "test-boot", "armv7a", "ferrix.unisolated").is_ok());
        assert!(
            verdict(
                &table,
                &present,
                "test-boot",
                "aarch64",
                "ferrix.unisolated"
            )
            .is_err()
        );
    }

    #[test]
    fn level_none_says_and_a_raised_level_refuses() {
        let table = table();
        let none = profile("max", "none", Some("sc4"));
        let raised = profile("max", "sc4", None);
        let said = verdict(&table, &none, "test-flags", "aarch64", "ferrix.checks=skip").unwrap();
        assert!(said.iter().any(|line| line.contains("not max's row")));
        let refused = verdict(
            &table,
            &raised,
            "test-flags",
            "aarch64",
            "ferrix.checks=skip",
        );
        assert!(refused.is_err_and(|error| {
            let error = error.to_string();
            error.contains("ferrix.checks=skip") && error.contains("in no exception for test-flags")
        }));
        // A row's own option, through the test's key: excepted at either level, and
        // refused at the raised one for any other test.
        let line = "ferrix.init=/sbin/init ferrix.devmgr=init";
        assert!(verdict(&table, &raised, "test-init", "aarch64", line).is_ok());
        assert!(verdict(&table, &raised, "test-shell", "aarch64", line).is_err());
        // Inside the set: nothing said.
        let inside = verdict(
            &table,
            &raised,
            "test-flags",
            "aarch64",
            "ferrix.checks=run",
        );
        assert!(inside.is_ok_and(|said| said.is_empty()));
    }

    #[test]
    fn a_word_never_excused_is_excused_by_no_line() {
        let mut table = table();
        let none = profile("max", "none", Some("sc4"));
        let said = verdict(
            &table,
            &none,
            "test-driver-model",
            "aarch64",
            "ferrix.unisolated",
        )
        .unwrap();
        assert!(
            said.iter()
                .any(|line| line.contains("never excused under max"))
        );
        // A line that excepts it does not excuse it, and is a problem of the table.
        table.exceptions.push(Exception {
            tests: vec!["test-driver-model".to_owned()],
            profile: "max".to_owned(),
            arch: "*".to_owned(),
            option: "ferrix.unisolated".to_owned(),
            why: "planted".to_owned(),
            not_shown: "planted".to_owned(),
        });
        let raised = profile("max", "sc4", None);
        assert!(
            verdict(
                &table,
                &raised,
                "test-driver-model",
                "aarch64",
                "ferrix.unisolated"
            )
            .is_err()
        );
        let problems = table.problems(&[none, profile("present", "present", None)]);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("never excused under max")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_table_that_breaks_its_rules_is_refused() {
        let profiles = [
            profile("max", "none", Some("sc4")),
            profile("present", "present", None),
        ];
        assert_eq!(table().problems(&profiles), Vec::<String>::new());
        let with = |change: &dyn Fn(&mut Exception)| {
            let mut table = table();
            change(&mut table.exceptions[0]);
            table.problems(&profiles)
        };
        for (what, problems) in [
            (
                "permits the word",
                with(&|line| line.option = "ferrix.checks=run".to_owned()),
            ),
            (
                "permits the word",
                with(&|line| line.option = "ferrix.init=*".to_owned()),
            ),
            (
                "is no profile",
                with(&|line| line.profile = "quick".to_owned()),
            ),
            (
                "is no architecture",
                with(&|line| line.arch = "riscv".to_owned()),
            ),
            (
                "nothing the row does not show",
                with(&|line| line.not_shown = " ".to_owned()),
            ),
            (
                "never every test",
                with(&|line| line.tests = vec!["*".to_owned()]),
            ),
        ] {
            assert!(
                problems.iter().any(|problem| problem.contains(what)),
                "{what}: {problems:?}"
            );
        }
        assert!(Table::parse("test", "exceptions = [ { tests = [\"a\"] } ]").is_err());
    }

    /// The table in the tree keeps its rules against the profiles in the tree, and
    /// holds the lines the rulings name (10522 (C), 10775 X1, 10963 S6).
    #[test]
    fn the_tree_s_table_keeps_its_rules() {
        let table = Table::load().unwrap();
        let profiles: Vec<Profile> = crate::flags::profile_names()
            .unwrap()
            .iter()
            .map(|name| Profile::load(name).unwrap())
            .collect();
        assert_eq!(table.problems(&profiles), Vec::<String>::new());
        let of = |name: &str| {
            profiles
                .iter()
                .find(|profile| profile.name == name)
                .unwrap()
        };
        for (test, profile, arch, line) in [
            ("test-boot", "present", "armv7a", "ferrix.unisolated"),
            (
                "test-init",
                "present",
                "x86_64",
                "ferrix.init=/sbin/init ferrix.devmgr=init ferrix.checks=skip",
            ),
            (
                "test-refused-fork",
                "present",
                "x86_64",
                "ferrix.check_refuse_process=60",
            ),
        ] {
            let said = verdict(&table, of(profile), test, arch, line).unwrap();
            assert!(
                !said.is_empty() && said.iter().all(|said| said.contains("excepted for")),
                "{test} under {profile} on {arch}: {said:?}"
            );
        }
        // test-init's image under a `personality=user` profile carries no
        // `ferrix.devmgr=init` (ledger 10963 S6): the table excepts it no longer, the line
        // xtask writes there is inside `max`'s set, and the old line would not be `max`'s row.
        let inside = "ferrix.init=/sbin/init";
        let said = verdict(&table, of("max"), "test-init", "aarch64", inside).unwrap();
        assert_eq!(said, Vec::<String>::new());
        let outside = "ferrix.init=/sbin/init ferrix.devmgr=init";
        let said = verdict(&table, of("max"), "test-init", "aarch64", outside).unwrap();
        assert!(
            !said.is_empty() && said.iter().all(|said| !said.contains("excepted for")),
            "{said:?}"
        );
        // `present` is above level none: a row's own word that no line names refuses
        // its image, and `ferrix.unisolated` is excused under `fast` and `max` by none.
        assert!(verdict(&table, of("present"), "test-threads", "x86_64", "nokaslr").is_err());
        assert!(
            verdict(
                &table,
                of("present"),
                "test-boot",
                "x86_64",
                "ferrix.unisolated"
            )
            .is_err()
        );
        for name in ["fast", "max"] {
            let said = verdict(
                &table,
                of(name),
                "test-driver-model",
                "aarch64",
                "ferrix.unisolated",
            )
            .unwrap();
            assert!(said.iter().any(|said| said.contains("never excused")));
        }
    }
}
