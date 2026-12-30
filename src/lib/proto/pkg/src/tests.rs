//! The reader against every form it takes and a sample of what it refuses;
//! a record through render and parse; the plan's refusals, each one.

extern crate std;

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use crate::index;
use crate::manifest::{self, Abi, Build, Dependency, Source, Version};
use crate::plan::plan;
use crate::record::{self, Installed, Record};
use crate::toml::{self, Value};

/// An app's manifest with every table.
const APP: &str = r#"
# A comment, and one after a value.
[package]
name = "ferrofetch"            # the folder's name
version = "0.1.0"
description = "The mark, and a few lines about the machine."
license = "MIT"
abi = "native"
arches = ["x86_64", "aarch64", "armv7a",]
depends = ["zlib >= 1.3", "curl"]

[[package.files]]
from = "ferrofetch"
to = "bin/ferrofetch"
mode = "755"

[[package.files]]
from = "share/ferrofetch.txt"
source = "folder"
to = "usr/share/ferrofetch/note.txt"
mode = "644"

[build]
kind = "cargo"

[image]
default = false

[check]
host-tests = true

[[smoke]]
run = "ferrofetch --no-logo --no-color"
expect = "OS: Ferrix"

[[smoke]]
run = "ferrofetch --version"
expect = "ferrofetch \"0.1\""

[[test]]
name = "serves"
guest = "ferrofetch --serve 80 &"
expect = ["listening on 80", "200 OK"]
profiles = ["max", "present"]
arches = ["x86_64"]
memory = "2048"
timeout = "300"
host = "tests/serves.sh"
forward = ["80", "443"]
rows = "tests/serves.rows.toml"

[[test]]
name = "version"
guest = "ferrofetch --version"
expect = ["ferrofetch 0.1"]
profiles = ["present"]
"#;

#[test]
fn a_manifest_with_every_table_reads() {
    let recipe = manifest::recipe(APP).expect("it reads");
    let package = &recipe.package;
    assert_eq!(package.name, "ferrofetch");
    assert_eq!(package.version.as_str(), "0.1.0");
    assert_eq!(package.abi, Abi::Native);
    assert_eq!(package.arches, ["x86_64", "aarch64", "armv7a"]);
    assert_eq!(
        package.depends,
        [
            Dependency::parse("zlib >= 1.3").expect("a dependency"),
            Dependency::parse("curl").expect("a dependency"),
        ]
    );
    assert_eq!(recipe.files.len(), 2);
    assert_eq!(recipe.files[0].to, "bin/ferrofetch");
    assert_eq!(recipe.files[0].mode, 0o755);
    assert_eq!(recipe.files[1].mode, 0o644);
    assert_eq!(recipe.files[0].source, Source::Build, "the default");
    assert_eq!(recipe.files[1].source, Source::Folder);
    assert_eq!(recipe.build, Build::Cargo);
    assert!(!recipe.default);
    assert!(recipe.host_tests);
    assert_eq!(recipe.smoke.len(), 2);
    assert_eq!(recipe.smoke[1].expect, "ferrofetch \"0.1\"");
    assert_eq!(recipe.tests.len(), 2);
    let serves = &recipe.tests[0];
    assert_eq!(serves.name, "serves");
    assert_eq!(serves.guest, "ferrofetch --serve 80 &");
    assert_eq!(serves.expect, ["listening on 80", "200 OK"]);
    assert_eq!(serves.profiles, ["max", "present"]);
    assert_eq!(serves.arches, ["x86_64"]);
    assert_eq!(serves.memory, Some(2048));
    assert_eq!(serves.timeout, Some(300));
    assert_eq!(serves.host.as_deref(), Some("tests/serves.sh"));
    assert_eq!(serves.forward, [80, 443]);
    assert_eq!(serves.rows.as_deref(), Some("tests/serves.rows.toml"));
    let version = &recipe.tests[1];
    assert!(version.arches.is_empty(), "every arch the package has");
    assert_eq!((version.memory, version.timeout), (None, None));
    assert!(version.host.is_none() && version.forward.is_empty());
    assert!(version.rows.is_none());
}

#[test]
fn a_test_row_is_read_strictly() {
    refused("name = \"serves\"", "name = \"Serves\"", "lower-case");
    refused("name = \"version\"", "name = \"serves\"", "`serves` twice");
    refused(
        "guest = \"ferrofetch --version\"",
        "guest = \" \"",
        "a command line",
    );
    refused(
        "expect = [\"ferrofetch 0.1\"]",
        "expect = []",
        "at least one line",
    );
    refused(
        "expect = [\"ferrofetch 0.1\"]",
        "expect = [\"ferrofetch 0.1\", \"\"]",
        "none of them empty",
    );
    refused(
        "profiles = [\"present\"]",
        "profiles = []",
        "at least one profile",
    );
    refused(
        "profiles = [\"present\"]",
        "profiles = [\"Max\"]",
        "profile's name",
    );
    refused(
        "arches = [\"x86_64\"]\nmemory",
        "arches = [\"riscv64\"]\nmemory",
        "`riscv64` is not one of",
    );
    refused(
        "memory = \"2048\"",
        "memory = \"2 GiB\"",
        "not a number from 64",
    );
    refused(
        "memory = \"2048\"",
        "memory = \"32\"",
        "not a number from 64",
    );
    refused(
        "timeout = \"300\"",
        "timeout = \"0\"",
        "not a number from 1",
    );
    refused(
        "timeout = \"300\"",
        "timeout = \"+300\"",
        "not a number from 1",
    );
    refused(
        "host = \"tests/serves.sh\"",
        "host = \"../serves.sh\"",
        "path in the app's folder",
    );
    refused(
        "forward = [\"80\", \"443\"]",
        "forward = [\"0\"]",
        "not a TCP port",
    );
    refused(
        "forward = [\"80\", \"443\"]",
        "forward = [\"65536\"]",
        "not a TCP port",
    );
    refused(
        "forward = [\"80\", \"443\"]",
        "forward = [\"080\"]",
        "not a TCP port",
    );
    refused(
        "host = \"tests/serves.sh\"\n",
        "",
        "only a row with a `host` script",
    );
    refused(
        "rows = \"tests/serves.rows.toml\"",
        "rows = \"../serves.rows.toml\"",
        "rows: `../serves.rows.toml` is not a path in the app's folder",
    );
    refused(
        "[[test]]\nname = \"version\"",
        "[[test]]\nname = \"version\"\nkernel = \"x\"",
        "no key `kernel`",
    );
    refused(
        "[[test]]\nname = \"version\"",
        "[[tests]]\nname = \"version\"",
        "`tests` is not a table",
    );
}

#[test]
fn a_test_runs_only_where_its_package_is_built() {
    let text = APP.replacen(
        "arches = [\"x86_64\", \"aarch64\", \"armv7a\",]",
        "arches = [\"aarch64\"]",
        1,
    );
    let error = manifest::recipe(&text).expect_err("x86_64 is not the package's");
    assert!(
        error.0.contains("not one the package is built for"),
        "{error}"
    );
}

#[test]
fn an_app_has_a_bounded_number_of_tests() {
    let mut text = String::from(APP);
    for index in 0..manifest::MOST_TESTS {
        text.push_str(&format!(
            "\n[[test]]\nname = \"t{index}\"\nguest = \"true\"\nexpect = [\"x\"]\nprofiles = [\"max\"]\n"
        ));
    }
    let error = manifest::recipe(&text).expect_err("too many rows");
    assert!(error.0.contains("at most 64"), "{error}");
}

#[test]
fn the_optional_tables_have_their_defaults() {
    let minimal = r#"
[package]
name = "a"
version = "1"
description = ""
license = "MIT"
abi = "linux"
arches = ["x86_64"]

[[package.files]]
from = "a"
to = "bin/a"
mode = "755"
"#;
    let recipe = manifest::recipe(minimal).expect("it reads");
    assert!(recipe.package.depends.is_empty());
    assert_eq!(recipe.build, Build::Cargo);
    assert!(recipe.default, "an app is in the images unless it says not");
    assert!(!recipe.host_tests);
    assert!(recipe.smoke.is_empty());
    assert!(recipe.tests.is_empty());
}

/// `APP` with `from` replaced by `to`, which must be refused with a message
/// containing `why`.
fn refused(from: &str, to: &str, why: &str) {
    assert!(APP.contains(from), "the sample has no {from:?}");
    let text = APP.replacen(from, to, 1);
    let error = manifest::recipe(&text).expect_err(to);
    assert!(
        error.0.contains(why),
        "{to:?}: {error} does not say {why:?}"
    );
}

#[test]
fn a_manifest_is_read_strictly() {
    refused("default = false", "defualt = false", "no key `defualt`");
    refused("[image]", "[images]", "`images` is not a table");
    refused("name = \"ferrofetch\"", "name = \"Ferro\"", "lower-case");
    refused(
        "name = \"ferrofetch\"",
        "name = \"9fetch\"",
        "from a letter",
    );
    refused(
        "version = \"0.1.0\"",
        "version = \"0.1-beta\"",
        "numbers and dots",
    );
    refused("abi = \"native\"", "abi = \"posix\"", "not native or linux");
    refused("\"armv7a\",]", "\"riscv64\"]", "`riscv64` is not one of");
    refused("\"curl\"]", "\"curl <= 2\"]", "`curl <= 2` is not");
    refused(
        "to = \"bin/ferrofetch\"",
        "to = \"/bin/ferrofetch\"",
        "leading `/`",
    );
    refused(
        "to = \"bin/ferrofetch\"",
        "to = \"bin/../etc/passwd\"",
        "`..`",
    );
    refused(
        "to = \"usr/share/ferrofetch/note.txt\"",
        "to = \"bin/ferrofetch\"",
        "installed twice",
    );
    refused("mode = \"755\"", "mode = \"rwx\"", "octal");
    refused("mode = \"755\"", "mode = \"17777\"", "octal");
    refused("kind = \"cargo\"", "kind = \"make\"", "not cargo or script");
    refused("default = false", "default = \"no\"", "true or false");
    refused(
        "host-tests = true",
        "host-tests = true\nhost-tests = false",
        "given twice",
    );
    refused("[build]", "[package]", "given twice");
    refused("mode = \"755\"", "mode = \"755", "not closed");
    refused("mode = \"755\"", "mode = 755", "a value is a string");
    refused("mode = \"755\"", "mode = \"755\" \"644\"", "text after");
    refused("mode = \"755\"", "mode = \"7\\x55\"", "an escape");
}

#[test]
fn a_license_is_an_spdx_expression() {
    for good in [
        "MIT",
        "GPL-2.0-only",
        "MIT OR Apache-2.0",
        "LGPL-2.1-or-later",
        "GPL-2.0+",
        "(MIT OR Apache-2.0) AND BSD-3-Clause",
        "GPL-2.0-only WITH Linux-syscall-note",
    ] {
        let text = APP.replacen("license = \"MIT\"", &format!("license = \"{good}\""), 1);
        let recipe = manifest::recipe(&text).unwrap_or_else(|error| panic!("{good}: {error}"));
        assert_eq!(recipe.package.license, good);
    }
    for bad in [
        "",
        "MIT OR",
        "OR MIT",
        "(MIT",
        "MIT)",
        "MIT Apache-2.0",
        "M I T",
        "9MIT",
        "MIT/X11",
    ] {
        refused(
            "license = \"MIT\"",
            &format!("license = \"{bad}\""),
            "not an SPDX expression",
        );
    }
    refused("license = \"MIT\"\n", "", "has no `license`");
}

#[test]
fn a_manifest_needs_a_package_and_a_file() {
    let error = manifest::recipe("[build]\nkind = \"cargo\"\n").expect_err("no package");
    assert!(error.0.contains("no [package]"), "{error}");
    let no_files: String = APP
        .lines()
        .filter(|line| {
            !line.starts_with("[[package.files]]")
                && !line.starts_with("from")
                && !line.starts_with("to =")
                && !line.starts_with("mode")
                && !line.starts_with("source")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    let error = manifest::recipe(&no_files).expect_err("no files");
    assert!(error.0.contains("at least one file"), "{error}");
}

#[test]
fn a_file_of_the_folder_stays_in_it() {
    let folder = APP.replace(
        "from = \"share/ferrofetch.txt\"",
        "from = \"../statd/secret\"",
    );
    assert_ne!(folder, APP, "the line replaced");
    let error = manifest::recipe(&folder).expect_err("a path out of the folder");
    assert!(
        error.0.contains("not a path in the app's folder"),
        "{error}"
    );

    let elsewhere = APP.replace("source = \"folder\"", "source = \"network\"");
    assert_ne!(elsewhere, APP, "the line replaced");
    let error = manifest::recipe(&elsewhere).expect_err("an unknown source");
    assert!(error.0.contains("not `build` or `folder`"), "{error}");
}

#[test]
fn a_tree_is_taken_whole_and_has_no_mode() {
    let tree = r#"
[package]
name = "git"
version = "2.51.0"
description = "git"
license = "MIT"
abi = "linux"
arches = ["x86_64"]

[[package.files]]
from = "usr/libexec/git-core"
tree = true
to = "usr/libexec/git-core"
"#;
    let recipe = manifest::recipe(tree).expect("it reads");
    assert!(recipe.files[0].tree);
    assert_eq!(recipe.files[0].mode, manifest::TREE_MODE);

    let error = manifest::recipe(&format!("{tree}mode = \"755\"\n")).expect_err("a mode");
    assert!(error.0.contains("is a tree"), "{error}");
    let error = manifest::recipe(&tree.replace("tree = true\n", "")).expect_err("no mode");
    assert!(error.0.contains("has no `mode`"), "{error}");
    let error = manifest::recipe(&tree.replace("tree = true", "tree = \"yes\""))
        .expect_err("not a boolean");
    assert!(error.0.contains("true or false"), "{error}");
}

#[test]
fn strings_survive_being_written_and_read() {
    for text in [
        "plain",
        "a \"quote\"",
        "back\\slash",
        "tab\there",
        "line\nbreak",
        "#not a comment",
        "",
    ] {
        let mut written = String::new();
        toml::write_string(&mut written, text).expect("a String takes it");
        let document = toml::parse(&format!("[t]\nk = {written}\n")).expect("it reads back");
        let value = document.table("t").and_then(|table| table.get("k"));
        assert_eq!(value, Some(&Value::String(text.to_owned())), "{written}");
    }
}

#[test]
fn versions_compare_number_by_number() {
    let v = |text| Version::parse(text).expect(text);
    assert!(v("1.10") > v("1.9"));
    assert!(v("1.2") == v("1.2"));
    assert_eq!(v("1.2").cmp(&v("1.2.0")), core::cmp::Ordering::Equal);
    assert!(v("2") > v("1.99.99"));
    for bad in ["", "1.", ".1", "1..2", "a", "1.2.3.4.5", "99999999999"] {
        assert_eq!(Version::parse(bad), None, "{bad:?}");
    }
    let needs = Dependency::parse("zlib >= 1.3").expect("a dependency");
    assert!(needs.accepts(&v("1.3")));
    assert!(needs.accepts(&v("1.3.1")));
    assert!(!needs.accepts(&v("1.2.13")));
    assert!(
        Dependency::parse("zlib")
            .expect("a name")
            .accepts(&v("0.1"))
    );
}

/// A record of `name` at `version` owning `paths`, needing `depends`.
fn package(name: &str, version: &str, depends: &[&str], paths: &[&str]) -> Record {
    let text = format!(
        "[package]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"\"\nlicense = \"MIT\"\nabi = \"linux\"\n\
         arches = [\"x86_64\"]\ndepends = [{}]\n{}",
        depends
            .iter()
            .map(|d| format!("\"{d}\""))
            .collect::<Vec<_>>()
            .join(", "),
        paths
            .iter()
            .map(|path| {
                let file = Installed::of(path, 0o644, path.as_bytes());
                let mut hex = String::new();
                for byte in file.digest {
                    hex.push_str(&format!("{byte:02x}"));
                }
                format!(
                    "\n[[files]]\npath = \"{path}\"\nmode = \"644\"\nsize = \"{}\"\nblake2b = \"{hex}\"\n",
                    path.len()
                )
            })
            .collect::<String>(),
    );
    record::parse(&text).expect("a record")
}

#[test]
fn a_record_reads_back_what_was_written() {
    let recipe = manifest::recipe(APP).expect("it reads");
    let mut built = recipe.package;
    built.arches = vec!["aarch64".to_owned()];
    let record = Record {
        package: built,
        files: vec![
            Installed::of("bin/ferrofetch", 0o755, b"\x7fELF..."),
            Installed::of("usr/share/ferrofetch/note.txt", 0o644, b""),
            Installed::link("usr/bin/ferrofetch", "../../bin/ferrofetch"),
        ],
    };
    let text = record::render(&record);
    assert_eq!(record::parse(&text), Ok(record.clone()));
    assert!(
        text.contains("path = \"usr/bin/ferrofetch\"\nlink = \"../../bin/ferrofetch\"\n"),
        "{text}"
    );
    assert!(
        text.contains("depends = [\"zlib >= 1.3\", \"curl\"]"),
        "{text}"
    );
    assert!(text.contains("mode = \"755\""), "{text}");
    // The empty file's digest is BLAKE2b-256 of nothing.
    assert!(
        text.contains("0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8"),
        "{text}"
    );
    assert_eq!(
        record::path("ferrofetch"),
        "lib/ferrix/packages/ferrofetch.toml"
    );
    let paths: Vec<String> = record.paths().collect();
    assert_eq!(
        paths,
        [
            "bin/ferrofetch",
            "usr/share/ferrofetch/note.txt",
            "usr/bin/ferrofetch",
            "lib/ferrix/packages/ferrofetch.toml",
        ]
    );
}

#[test]
fn a_record_is_for_one_architecture_and_safe_paths() {
    let mut text = record::render(&package("a", "1", &[], &["bin/a"]));
    text = text.replace(
        "arches = [\"x86_64\"]",
        "arches = [\"x86_64\", \"aarch64\"]",
    );
    assert!(record::parse(&text).is_err());
    let unsafe_path = record::render(&package("a", "1", &[], &["bin/a"])).replace("bin/a", "../a");
    assert!(record::parse(&unsafe_path).is_err());
    let short = record::render(&package("a", "1", &[], &["bin/a"])).replacen(
        "blake2b = \"",
        "blake2b = \"0",
        1,
    );
    assert!(record::parse(&short).is_err());
}

#[test]
fn a_package_puts_nothing_in_the_system_s_places_or_beneath_its_own_link() {
    let record_of = |files: Vec<Installed>| {
        let mut record = package("a", "1", &[], &["bin/a"]);
        record.files = files;
        record::render(&record)
    };
    let file = |path: &str| Installed::of(path, 0o644, b"x");
    for (files, why) in [
        (vec![file(".ferrix/slot")], "is under `.ferrix/`"),
        (vec![file(".ferrix")], "is under `.ferrix/`"),
        (
            vec![file("var/lib/pkg/requested")],
            "is under `var/lib/pkg/`",
        ),
        (
            vec![file("lib/ferrix/packages/b.toml")],
            "is under `lib/ferrix/packages/`",
        ),
        (
            vec![
                Installed::link("usr/lib/a", "/lib/ferrix/generators"),
                file("usr/lib/a/run"),
            ],
            "`usr/lib/a/run` is beneath `usr/lib/a`, a link the same package puts down",
        ),
    ] {
        let error = record::parse(&record_of(files)).expect_err(why);
        assert!(error.0.contains(why), "{error} does not say {why:?}");
    }
    // Near names are not those places, and a file beside a link is fine.
    for files in [
        vec![
            file(".ferrixrc"),
            file("var/lib/pkgs/x"),
            file("lib/ferrix/packaged"),
        ],
        vec![Installed::link("usr/lib/a", "b"), file("usr/lib/ab/run")],
    ] {
        assert!(record::parse(&record_of(files)).is_ok());
    }
    // A recipe is held to the same places.
    let text = APP.replacen("to = \"bin/ferrofetch\"", "to = \"var/lib/pkg/lock\"", 1);
    assert_ne!(text, APP);
    let error = manifest::recipe(&text).expect_err("a reserved place");
    assert!(error.0.contains("is under `var/lib/pkg/`"), "{error}");
}

#[test]
fn the_plan_puts_dependencies_first() {
    let set = [
        package("git", "2.47", &["zlib >= 1.3", "curl"], &["bin/git"]),
        package("curl", "8.11", &["zlib"], &["bin/curl"]),
        package("zlib", "1.3.1", &[], &["lib/libz.so"]),
        package("ferrofetch", "0.1.0", &[], &["bin/ferrofetch"]),
    ];
    assert_eq!(plan(&set), Ok(vec![2, 1, 0, 3]));
    assert_eq!(plan(&[]), Ok(vec![]));
}

/// The plan's refusal of `set`, which must mention `why`.
fn plan_refuses(set: &[Record], why: &str) {
    let error = plan(set).expect_err(why);
    assert!(error.0.contains(why), "{error} does not say {why:?}");
}

#[test]
fn the_plan_refuses_a_set_that_does_not_install() {
    plan_refuses(
        &[package("git", "2", &["zlib"], &["bin/git"])],
        "`git` needs `zlib`, which is not in the set",
    );
    plan_refuses(
        &[
            package("git", "2", &["zlib >= 1.3"], &["bin/git"]),
            package("zlib", "1.2.13", &[], &["lib/libz.so"]),
        ],
        "the set has 1.2.13",
    );
    plan_refuses(
        &[
            package("a", "1", &[], &["bin/a"]),
            package("a", "2", &[], &["bin/a2"]),
        ],
        "`a` is in the set twice",
    );
    plan_refuses(
        &[
            package("a", "1", &[], &["bin/tool"]),
            package("b", "1", &[], &["bin/tool"]),
        ],
        "`bin/tool` is installed by both `a` and `b`",
    );
    // A file where another package's record goes is refused by its record
    // already (`a_package_puts_nothing_in_the_system_s_places_...`).
    plan_refuses(
        &[
            package("a", "1", &["b"], &["bin/a"]),
            package("b", "1", &["c"], &["bin/b"]),
            package("c", "1", &["a"], &["bin/c"]),
        ],
        "depends on itself",
    );
    plan_refuses(
        &[package("a", "1", &["a"], &["bin/a"])],
        "depends on itself",
    );
}

/// An index of `entries`, each `(name, version, depends, security)`, with a
/// file, size and digest made up from the name and version.
fn index_of(sequence: u64, entries: &[(&str, &str, &[&str], bool)]) -> index::Index {
    index::Index {
        arch: "x86_64".to_owned(),
        sequence,
        entries: entries
            .iter()
            .map(|(name, version, depends, security)| index::Entry {
                name: (*name).to_owned(),
                version: Version::parse(version).expect("a version"),
                file: format!("{name}-{version}-x86_64.fxpkg"),
                size: 10,
                sha256: index::sha256(format!("{name} {version}").as_bytes()),
                depends: depends
                    .iter()
                    .map(|d| Dependency::parse(d).expect("a dependency"))
                    .collect(),
                security: *security,
                advisory: security.then(|| format!("FXSA-2026-1: {name} {version}")),
                description: None,
            })
            .collect(),
    }
}

#[test]
fn an_index_reads_back_as_written() {
    let index = index_of(
        7,
        &[
            ("statd", "1.0", &[], false),
            ("statd", "1.1", &["base >= 1.0"], true),
            ("base", "1.0", &[], false),
        ],
    );
    let text = index::render(&index);
    assert_eq!(index::parse(&text), Ok(index));
    assert!(text.contains("security = true\nadvisory = \"FXSA-2026-1: statd 1.1\""));
    // SHA-256 is FIPS 180-4's: "abc".
    assert_eq!(
        index::hex(&index::sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// `text`, an index, is refused with an error that mentions `why`.
fn index_refuses(text: &str, why: &str) {
    let error = index::parse(text).expect_err(why);
    assert!(error.0.contains(why), "{error} does not say {why:?}");
}

#[test]
fn an_index_refuses_what_it_does_not_write() {
    let good = index::render(&index_of(3, &[("statd", "1.1", &[], true)]));
    assert!(index::parse(&good).is_ok());
    let digest = index::hex(&index::sha256(b"statd 1.1"));
    for (from, to, why) in [
        ("arch = \"x86_64\"", "arch = \"sparc\"", "is not one of"),
        ("sequence = \"3\"", "sequence = \"-3\"", "is not a number"),
        ("sequence = \"3\"", "sequence = \"\"", "is not a number"),
        (
            "name = \"statd\"",
            "name = \"Statd\"",
            "is not a package name",
        ),
        ("version = \"1.1\"", "version = \"1.x\"", "is not a version"),
        (
            "statd-1.1-x86_64.fxpkg",
            "../statd-1.1-x86_64.fxpkg",
            "is not a package file's name",
        ),
        (
            "statd-1.1-x86_64.fxpkg",
            "statd.tar",
            "is not a package file's name",
        ),
        ("size = \"10\"", "size = \"ten\"", "is not a number"),
        (
            digest.as_str(),
            digest.get(2..).expect("hex"),
            "is not 32 bytes",
        ),
        (
            "security = true\n",
            "",
            "an advisory on a version that is not",
        ),
        (
            "advisory = \"FXSA-2026-1: statd 1.1\"\n",
            "",
            "a security fix without an advisory",
        ),
        ("FXSA-2026-1: statd 1.1", "", "an advisory is one line"),
        (
            "FXSA-2026-1: statd 1.1",
            "two\\nlines",
            "an advisory is one line",
        ),
        (
            "security = true",
            "security = \"yes\"",
            "security is true or false",
        ),
        (
            "depends = []",
            "depends = [\"Base\"]",
            "is not a dependency",
        ),
        ("[index]", "[repository]", "is not in an index"),
        (
            "sequence = \"3\"",
            "sequence = \"3\"\nmirror = \"x\"",
            "has no key `mirror`",
        ),
    ] {
        assert!(good.contains(from), "{from}");
        index_refuses(&good.replacen(from, to, 1), why);
    }
    let long = "x".repeat(index::ADVISORY_MAX + 1);
    index_refuses(
        &good.replacen("FXSA-2026-1: statd 1.1", &long, 1),
        "an advisory is one line",
    );
    let twice = index::render(&index_of(
        3,
        &[("statd", "1.1", &[], false), ("statd", "1.1", &[], false)],
    ));
    index_refuses(&twice, "statd 1.1 is in the index twice");
    index_refuses("", "an index has no [index]");
}

#[test]
fn newer_names_each_version_waiting_and_the_security_fixes_it_brings() {
    let index = index_of(
        5,
        &[
            ("statd", "1.0", &[], false),
            ("statd", "1.1", &[], true),
            ("statd", "1.2", &[], false),
            ("btop", "2.0", &[], false),
            ("curl", "8.0", &[], true),
        ],
    );
    let installed = [
        package("statd", "1.0", &[], &["bin/statd"]),
        package("btop", "2.0", &[], &["bin/btop"]),
        package("curl", "8.1", &[], &["bin/curl"]),
        package("zlib", "1.3", &[], &["lib/libz.so"]),
    ];
    let newer = index.newer(&installed);
    // btop is up to date, curl is newer than the repository's, zlib is not
    // in it: only statd has a newer version, and 1.1's fix comes with 1.2.
    assert_eq!(newer.len(), 1);
    let statd = &newer[0];
    assert_eq!(statd.name, "statd");
    assert_eq!(statd.installed.as_str(), "1.0");
    assert_eq!(statd.newest.version.as_str(), "1.2");
    let fixes: Vec<&str> = statd.fixes.iter().map(|e| e.version.as_str()).collect();
    assert_eq!(fixes, ["1.1"]);
    // Installed at the fixed version, nothing is waiting but 1.2.
    let at_fix = [package("statd", "1.1", &[], &["bin/statd"])];
    let newer = index.newer(&at_fix);
    assert_eq!(newer.len(), 1);
    assert!(newer[0].fixes.is_empty());
}

#[test]
fn an_upgrade_takes_the_newest_and_what_it_needs_by_minimum_version() {
    let index = index_of(
        5,
        &[
            ("app", "2.0", &["base >= 1.5", "extra"], false),
            ("base", "1.4", &[], false),
            ("base", "1.6", &[], false),
            ("base", "1.9", &[], false),
            ("extra", "1.0", &[], false),
            ("lib", "3.0", &[], false),
        ],
    );
    let names = |chosen: Vec<&index::Entry>| -> Vec<String> {
        chosen
            .iter()
            .map(|e| format!("{} {}", e.name, e.version))
            .collect()
    };
    // base 1.2 installed is too old for app 2.0: the newest base comes,
    // and extra, which is not installed, comes too.
    let installed = [
        package("app", "1.0", &["base"], &["bin/app"]),
        package("base", "1.2", &[], &["bin/base"]),
    ];
    let chosen = index
        .upgrade(&installed, &["app".to_owned()])
        .expect("an upgrade");
    assert_eq!(names(chosen), ["app 2.0", "base 1.9", "extra 1.0"]);
    // base 1.5 installed will do: it stays.
    let installed = [
        package("app", "1.0", &[], &["bin/app"]),
        package("base", "1.5", &[], &["bin/base"]),
        package("extra", "1.0", &[], &["bin/extra"]),
    ];
    let chosen = index
        .upgrade(&installed, &["app".to_owned()])
        .expect("an upgrade");
    assert_eq!(names(chosen), ["app 2.0"]);
    // Everything: base too, and a package the index lacks is passed over.
    let installed = [
        package("app", "2.0", &[], &["bin/app"]),
        package("base", "1.5", &[], &["bin/base"]),
        package("mine", "1.0", &[], &["bin/mine"]),
    ];
    let chosen = index.upgrade(&installed, &[]).expect("an upgrade");
    assert_eq!(names(chosen), ["base 1.9"]);
    // Up to date: nothing.
    let installed = [package("lib", "3.0", &[], &["lib/x"])];
    assert!(
        index
            .upgrade(&installed, &[])
            .expect("an upgrade")
            .is_empty()
    );
}

#[test]
fn an_install_by_name_takes_the_newest_and_what_it_needs() {
    let index = index_of(
        5,
        &[
            ("app", "1.0", &[], false),
            ("app", "2.0", &["base >= 1.5", "extra"], false),
            ("base", "1.6", &[], false),
            ("base", "1.9", &[], false),
            ("extra", "1.0", &[], false),
            ("tool", "1.0", &["missing"], false),
        ],
    );
    let names = |chosen: Vec<&index::Entry>| -> Vec<String> {
        chosen
            .iter()
            .map(|e| format!("{} {}", e.name, e.version))
            .collect()
    };
    // Nothing installed: app's newest, and the newest of what it needs.
    let chosen = index.install(&[], &["app".to_owned()]).expect("a plan");
    assert_eq!(names(chosen), ["app 2.0", "base 1.9", "extra 1.0"]);
    // base 1.5 installed will do, so it stays; too old a base is replaced.
    let installed = [package("base", "1.5", &[], &["bin/base"])];
    let chosen = index
        .install(&installed, &["app".to_owned()])
        .expect("a plan");
    assert_eq!(names(chosen), ["app 2.0", "extra 1.0"]);
    let installed = [package("base", "1.2", &[], &["bin/base"])];
    let chosen = index
        .install(&installed, &["app".to_owned()])
        .expect("a plan");
    assert_eq!(names(chosen), ["app 2.0", "base 1.9", "extra 1.0"]);
    // Two names, one the other needs: each chosen once.
    let chosen = index
        .install(&[], &["extra".to_owned(), "app".to_owned()])
        .expect("a plan");
    assert_eq!(names(chosen), ["extra 1.0", "app 2.0", "base 1.9"]);
    for (installed, asked, why) in [
        (
            vec![package("app", "1.0", &[], &["bin/app"])],
            vec!["app"],
            "app 1.0 is installed already; pkg upgrade app fetches a newer one",
        ),
        (vec![], vec!["nothing"], "the repository has no nothing"),
        (vec![], vec!["app", "app"], "app is named twice"),
        (
            vec![],
            vec!["tool"],
            "tool 1.0 needs missing, which neither this root nor the repository has",
        ),
    ] {
        let asked: Vec<String> = asked.into_iter().map(str::to_owned).collect();
        let error = index.install(&installed, &asked).expect_err(why);
        assert_eq!(error.0, why);
    }
}

#[test]
fn the_latest_of_each_package_is_its_newest_in_the_order_first_named() {
    let index = index_of(
        5,
        &[
            ("base", "1.0", &[], false),
            ("app", "1.0", &[], false),
            ("base", "1.2", &[], false),
            ("app", "0.9", &[], false),
        ],
    );
    let latest: Vec<String> = index
        .latest()
        .iter()
        .map(|e| format!("{} {}", e.name, e.version))
        .collect();
    assert_eq!(latest, ["base 1.2", "app 1.0"]);
}

#[test]
fn a_description_is_carried_one_line_and_bounded() {
    let mut index = index_of(4, &[("statd", "1.1", &[], false)]);
    index.entries[0].description = Some("the stat service".to_owned());
    let text = index::render(&index);
    assert!(text.contains("description = \"the stat service\""));
    assert_eq!(index::parse(&text), Ok(index.clone()));
    // An index written before descriptions reads, with none.
    index.entries[0].description = None;
    let old = index::render(&index);
    assert!(!old.contains("description"));
    assert_eq!(index::parse(&old), Ok(index));
    let long = "x".repeat(index::DESCRIPTION_MAX + 1);
    for bad in ["\"\"", "\"a\\nb\"", "true", &format!("\"{long}\"")] {
        index_refuses(
            &text.replace("\"the stat service\"", bad),
            "a description is one line",
        );
    }
}

#[test]
fn an_upgrade_refuses_what_it_cannot_meet() {
    let index = index_of(
        5,
        &[
            ("app", "2.0", &["missing"], false),
            ("tool", "2.0", &["base >= 3"], false),
            ("base", "2.0", &[], false),
            ("old", "1.0", &["newlib >= 2"], false),
            ("newlib", "1.0", &[], false),
            ("pin", "2.0", &["base >= 2.5"], false),
            ("dual", "2.0", &["base"], false),
        ],
    );
    let refused = |installed: &[Record], names: &[&str], why: &str| {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        let error = index.upgrade(installed, &names).expect_err(why);
        assert!(error.0.contains(why), "{error} does not say {why:?}");
    };
    let app = package("app", "1.0", &[], &["bin/app"]);
    refused(
        core::slice::from_ref(&app),
        &["app"],
        "app 2.0 needs missing, which neither this root nor the repository has",
    );
    refused(
        core::slice::from_ref(&app),
        &["nothing"],
        "nothing is not installed",
    );
    refused(
        &[package("ghost", "1.0", &[], &["bin/ghost"])],
        &["ghost"],
        "the repository has no ghost",
    );
    refused(
        &[package("tool", "1.0", &[], &["bin/tool"])],
        &["tool"],
        "tool 2.0 needs base >= 3, which neither",
    );
    refused(
        &[package("old", "0.9", &[], &["bin/old"])],
        &["old"],
        "old 1.0 needs newlib >= 2, which neither",
    );
    // pin needs base >= 2.5; the upgrade of base itself chose 2.0, which
    // the index's newest base cannot change: refused, not half done.
    refused(
        &[
            package("pin", "1.0", &[], &["bin/pin"]),
            package("base", "1.0", &[], &["bin/base"]),
        ],
        &["base", "pin"],
        "pin 2.0 needs base >= 2.5, which neither",
    );
}

/// An app that is a native service: every table of NATIVE-SERVICES-MANIFEST.md §2.
const SERVICE_APP: &str = r#"
[package]
name = "probe"
version = "0.1.0"
description = "A service."
license = "MIT"
abi = "native"
arches = ["x86_64"]

[[package.files]]
from = "front"
to = "sbin/probe-front"
mode = "755"

[[package.files]]
from = "back"
to = "sbin/probe-back"
mode = "755"

[[package.files]]
from = "share/bundle"
source = "folder"
to = "usr/share/probe/bundle"
mode = "644"

[[package.files]]
from = "share/chain.pem"
source = "folder"
to = "usr/share/probe/chain.pem"
mode = "644"

[service]
restart = "up-to 3"
log-rate = "512"

[[service.unit]]
name = "front"
image = "sbin/probe-front"
promise = "4MiB"
limit = "16MiB"
handed = ["bundle", "chain"]

[[service.unit]]
name = "back"
image = "sbin/probe-back"
promise = "64KiB"
limit = "1MiB"

[[service.image]]
name = "bundle"
file = "usr/share/probe/bundle"
kind = "data"

[[service.image]]
name = "chain"
file = "usr/share/probe/chain.pem"
kind = "public"

[[service.port]]
unit = "front"
protocol = "tcp"
port = "443"

[[service.port]]
unit = "front"
protocol = "tcp"
ports = "61000-61099"

[[service.link]]
from = "front"
to = "back"
name = "back"

[[service.tpm]]
unit = "back"
slot = "3"
"#;

#[test]
fn a_service_reads_every_table() {
    use crate::service::{ImageKind, Protocol};
    let recipe = manifest::recipe(SERVICE_APP).unwrap();
    let service = recipe.service.unwrap();
    assert_eq!(service.restarts, 3);
    assert_eq!(service.log_rate, Some(512));
    assert_eq!(service.units.len(), 2);
    assert_eq!(service.units[0].promise, 4 << 20);
    assert_eq!(service.units[0].limit, 16 << 20);
    assert_eq!(
        service.units[0].handed,
        vec!["bundle".to_owned(), "chain".to_owned()]
    );
    assert_eq!(service.images[0].kind, ImageKind::Data);
    assert_eq!(service.images[1].kind, ImageKind::Public);
    assert_eq!(service.ports[1].protocol, Protocol::Tcp);
    assert_eq!(
        (service.ports[1].first, service.ports[1].last),
        (61000, 61099)
    );
    assert_eq!(service.links[0].to, "back");
    assert_eq!(service.tpm[0].slot, 3);
    assert_eq!(service.reads_log, None);
    let reader = |unit: &str| {
        let with = format!("[service]\nreads-log = \"{unit}\"\n");
        manifest::recipe(&SERVICE_APP.replacen("[service]\n", &with, 1))
    };
    let read = reader("back").unwrap().service.unwrap().reads_log;
    assert_eq!(read.as_deref(), Some("back"));
    assert!(reader("nobody").is_err());
    assert!(manifest::recipe(APP).unwrap().service.is_none());
}

/// `SERVICE_APP` with `from` replaced by `to`, refused with words holding `why`.
fn service_refused(from: &str, to: &str, why: &str) {
    assert!(SERVICE_APP.contains(from), "{from}");
    let text = SERVICE_APP.replacen(from, to, 1);
    match manifest::recipe(&text) {
        Ok(_) => panic!("{to:?} was read"),
        Err(error) => assert!(error.0.contains(why), "{to:?}: {}", error.0),
    }
}

/// Every refusal of the service reader (NATIVE-SERVICES-MANIFEST.md §2), as a change to
/// `SERVICE_APP` and the words its refusal holds: each a QM check, each removed would let its
/// manifest through, and this test fail.
const SERVICE_REFUSALS: &[(&str, &str, &str)] = &[
    (
        "restart = \"up-to 3\"",
        "restart = \"always\"",
        "is not never or up-to",
    ),
    (
        "restart = \"up-to 3\"",
        "restart = \"up-to 1001\"",
        "is not never or up-to",
    ),
    (
        "log-rate = \"512\"",
        "log-rate = \"4096\"",
        "is not 1 to 2048",
    ),
    ("log-rate = \"512\"", "level = \"8\"", "NS-5b's"),
    (
        "log-rate = \"512\"",
        "colour = \"8\"",
        "has no key `colour`",
    ),
    (
        "name = \"front\"\nimage",
        "name = \"Front\"\nimage",
        "is not 1 to 15",
    ),
    (
        "name = \"back\"\nimage",
        "name = \"front\"\nimage",
        "`front` twice",
    ),
    (
        "image = \"sbin/probe-front\"",
        "image = \"sbin/elsewhere\"",
        "no file the package installs",
    ),
    (
        "image = \"sbin/probe-back\"",
        "image = \"usr/share/probe/bundle\"",
        "not installed as a program",
    ),
    ("promise = \"4MiB\"", "promise = \"4 MiB\"", "is not a size"),
    (
        "promise = \"4MiB\"",
        "promise = \"32MiB\"",
        "the promise is whole pages, at most the limit",
    ),
    (
        "promise = \"64KiB\"",
        "promise = \"3KiB\"",
        "the promise is whole pages",
    ),
    ("limit = \"16MiB\"", "limit = \"2GiB\"", "of at most 1GiB"),
    (
        "handed = [\"bundle\", \"chain\"]",
        "handed = [\"bundle\", \"other\"]",
        "`other` is no [[service.image]]",
    ),
    (
        "handed = [\"bundle\", \"chain\"]",
        "handed = [\"bundle\", \"bundle\"]",
        "`bundle` twice",
    ),
    (
        "handed = [\"bundle\", \"chain\"]",
        "handed = [\"bundle\", \"chain\", \"a\", \"b\", \"c\"]",
        "at most 4",
    ),
    (
        "promise = \"64KiB\"",
        "promise = \"64KiB\"\norder = \"early\"",
        "NS-5b's",
    ),
    (
        "file = \"usr/share/probe/bundle\"",
        "file = \"usr/share/elsewhere\"",
        "no file the package installs",
    ),
    (
        "kind = \"data\"",
        "kind = \"secret\"",
        "is not image, data or public",
    ),
    ("port = \"443\"", "port = \"0\"", "is not a port"),
    (
        "port = \"443\"",
        "port = \"443\"\nephemeral = \"1024\"",
        "NS-5b's",
    ),
    ("port = \"443\"", "port = \"61050\"", "meets 61050-61050"),
    (
        "ports = \"61000-61099\"",
        "ports = \"61099-61000\"",
        "runs backwards",
    ),
    (
        "ports = \"61000-61099\"",
        "ports = \"61000\"",
        "is not FIRST-LAST",
    ),
    (
        "protocol = \"tcp\"\nport",
        "protocol = \"sctp\"\nport",
        "is not tcp or udp",
    ),
    (
        "unit = \"front\"\nprotocol = \"tcp\"\nport =",
        "unit = \"side\"\nprotocol = \"tcp\"\nport =",
        "`side` is no unit",
    ),
    (
        "to = \"back\"\nname",
        "to = \"front\"\nname",
        "a link joins two units",
    ),
    ("slot = \"3\"", "slot = \"8\"", "is not 0 to 7"),
    ("[[service.tpm]]", "[[service.grant]]", "NS-5b's"),
    (
        "[service]\nrestart",
        "[other]\nrestart",
        "not a table an app.toml has",
    ),
    (
        "[[service.tpm]]",
        "[[test]]\nname = \"t\"\nguest = \"true\"\nexpect = [\"x\"]\nprofiles = [\"max\"]\nrows = \"rows.toml\"\n\n[[service.tpm]]",
        "has its rows made from it",
    ),
    (
        "name = \"probe\"",
        "name = \"probe-with-a-name-long-enough\"",
        "past 31 bytes",
    ),
];

#[test]
fn a_service_is_read_strictly() {
    for (from, to, why) in SERVICE_REFUSALS {
        service_refused(from, to, why);
    }
}

/// A test's service file: `[service]` tables alone, read as the app's are (NATIVE-SERVICES-MANIFEST
/// §7, ledger 11776).
#[test]
fn a_tests_service_file_is_read_as_an_apps() {
    let recipe = manifest::recipe(SERVICE_APP).unwrap();
    let file = SERVICE_APP
        .split_once("[service]")
        .map(|(_, rest)| format!("[service]{rest}"))
        .unwrap();
    let file = file.as_str();
    let service = crate::service::read_test_file(file, "probe", &recipe.files).unwrap();
    assert_eq!(service.units.len(), 2);
    let error = crate::service::read_test_file(
        &format!("[package]\nname = \"x\"\n{file}"),
        "probe",
        &recipe.files,
    )
    .unwrap_err();
    assert!(
        error.0.contains("is not a table of a test's service file"),
        "{}",
        error.0
    );
    let error = crate::service::read_test_file("", "probe", &recipe.files).unwrap_err();
    assert!(error.0.contains("without [service]"), "{}", error.0);
    let error = crate::service::read_test_file(
        &file.replace("image = \"sbin/probe-back\"", "image = \"sbin/none\""),
        "probe",
        &recipe.files,
    )
    .unwrap_err();
    assert!(
        error.0.contains("no file the package installs"),
        "{}",
        error.0
    );
}

/// A `[[test]]` row names `rows` or `service`, never both.
#[test]
fn a_test_row_has_one_source_of_rows() {
    let text = format!(
        "{APP}\n[[test]]\nname = \"both\"\nguest = \"true\"\nexpect = [\"x\"]\nprofiles = [\"max\"]\nrows = \"r.toml\"\nservice = \"s.toml\"\n"
    );
    let error = manifest::recipe(&text).unwrap_err();
    assert!(
        error.0.contains("`rows` or `service`, not both"),
        "{}",
        error.0
    );
    let text = format!(
        "{APP}\n[[test]]\nname = \"up\"\nguest = \"true\"\nexpect = [\"x\"]\nprofiles = [\"max\"]\nservice = \"../s.toml\"\n"
    );
    let error = manifest::recipe(&text).unwrap_err();
    assert!(
        error.0.contains("is not a path in the app's folder"),
        "{}",
        error.0
    );
}

/// A manifest whose `[package]` names `config`, with a file at
/// `etc/app.conf`, a tree at `etc/app.d` and a program.
fn with_config(config: &str) -> String {
    format!(
        "[package]\nname = \"app\"\nversion = \"1.0\"\ndescription = \"d\"\nlicense = \"MIT\"\n\
         abi = \"linux\"\narches = [\"x86_64\"]\nconfig = {config}\n\n\
         [[package.files]]\nfrom = \"app.conf\"\nto = \"etc/app.conf\"\nmode = \"644\"\n\n\
         [[package.files]]\nfrom = \"app.d\"\ntree = true\nto = \"etc/app.d\"\n\n\
         [[package.files]]\nfrom = \"app\"\nto = \"bin/app\"\nmode = \"755\"\n"
    )
}

#[test]
fn configuration_files_are_named_and_carried_into_the_record() {
    let recipe = manifest::recipe(&with_config("[\"etc/app.conf\"]")).unwrap();
    assert_eq!(recipe.package.config, ["etc/app.conf"]);
    // Through a record and back.
    let record = Record {
        package: recipe.package,
        files: vec![
            Installed::of("etc/app.conf", 0o644, b"a = 1\n"),
            Installed::of("bin/app", 0o755, b"app"),
        ],
    };
    let text = record::render(&record);
    assert!(text.contains("config = [\"etc/app.conf\"]"), "{text}");
    assert_eq!(record::parse(&text).unwrap(), record);
    // A record without any is written as before: no `config` line.
    let mut plain = record.clone();
    plain.package.config.clear();
    assert!(!record::render(&plain).contains("config"));
    // A record naming a file it does not list is refused.
    let mut missing = record;
    missing.files.retain(|file| file.path != "etc/app.conf");
    let error = record::parse(&record::render(&missing)).unwrap_err();
    assert!(
        error.0.contains("not a file the package installs"),
        "{error}"
    );
}

#[test]
fn a_configuration_file_is_a_plain_file_under_etc() {
    for (config, why) in [
        ("[\"bin/app\"]", "not a path under etc/"),
        ("[\"etc/../x\"]", "not a path under etc/"),
        ("[\"/etc/app.conf\"]", "not a path under etc/"),
        ("[\"etc/app.d\"]", "a link or a tree"),
        ("[\"etc/none.conf\"]", "not a file the package installs"),
        ("[\"etc/app.conf\", \"etc/app.conf\"]", "config:"),
    ] {
        let error = manifest::recipe(&with_config(config)).unwrap_err();
        assert!(error.0.contains(why), "{config}: {error}");
    }
    // The control: none at all reads, as every app's manifest does today.
    assert!(
        manifest::recipe(&with_config("[]"))
            .unwrap()
            .package
            .config
            .is_empty()
    );
}
