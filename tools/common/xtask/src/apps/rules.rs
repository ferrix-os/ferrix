//! The rules an app's own folder is held to beyond its lints (`docs/APPS.md`
//! §3.2 and §4): no assembly in the app's own sources, and, for an app that
//! links outside crates, those crates vendored in its `third_party/` as
//! `cargo vendor` writes them, built offline, held to the app's own
//! `deny.toml`, and with no build script that runs a compiler.
//!
//! The system's audits (the `asm!` allow-list, the unsafe and panic audits)
//! never read an app's folder: their roots are this tree's own. So what an
//! app may hold is said here, by discovery, naming no app. A vendored crate is
//! somebody else's code, read by its own `deny.toml` and the checks below,
//! and never by the rules for the app's own sources.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::App;
use crate::hotpath::json::Value;
use crate::{Error, Result, cargo, sha256};

/// Where an app keeps the crates it vendors.
pub(crate) const VENDORED: &str = "third_party";

/// The macros that introduce assembly, as `check-asm-budget.py` spells them.
const ASSEMBLY: [&str; 3] = ["asm!", "global_asm!", "naked_asm!"];

/// Build dependencies that exist to run a compiler or a native build from a
/// build script: a vendored crate that names one is refused.
const COMPILING_BUILD_DEPENDENCIES: [&str; 11] = [
    "cc",
    "cmake",
    "bindgen",
    "nasm-rs",
    "autotools",
    "pkg-config",
    "vcpkg",
    "cxx-build",
    "autocfg",
    "version_check",
    "rustc_version",
];

/// What in a build script's source starts a program: a vendored crate's
/// build script that has one is refused, whatever it starts.
const STARTS_A_PROGRAM: [&str; 2] = ["Command::new", "process::Command"];

/// Every rule of this module for `app`.
///
/// # Errors
///
/// The first rule `app` breaks, naming the file.
pub(crate) fn hold(app: &App) -> Result<()> {
    no_assembly(&app.dir)?;
    let vendored = app.dir.join(VENDORED);
    if vendored.is_dir() {
        vendored_crates(app, &vendored)?;
    }
    Ok(())
}

/// No `.rs` file of the app's own -- outside `third_party/` and `target/` --
/// writes assembly, and no assembly file is there (`docs/APPS.md` §4, rule 2).
pub(crate) fn no_assembly(dir: &Path) -> Result<()> {
    for path in own_files(dir)? {
        let name = path.to_string_lossy();
        if [".s", ".S", ".asm"]
            .iter()
            .any(|ending| name.ends_with(ending))
        {
            return Err(Error::new(format!(
                "{}: an assembly file in an app (docs/APPS.md section 4, rule 2)",
                path.display()
            )));
        }
        if !name.ends_with(".rs") {
            continue;
        }
        let text = fs::read_to_string(&path)
            .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
        if let Some((number, line)) = assembly_line(&text) {
            return Err(Error::new(format!(
                "{}:{number}: assembly in an app (docs/APPS.md section 4, rule 2): {}",
                path.display(),
                line.trim()
            )));
        }
    }
    Ok(())
}

/// The first line of `text` outside a comment that invokes one of
/// [`ASSEMBLY`], with its number from 1.
pub(super) fn assembly_line(text: &str) -> Option<(usize, &str)> {
    text.lines().enumerate().find_map(|(index, line)| {
        let code = line.split("//").next().unwrap_or_default();
        ASSEMBLY
            .iter()
            .any(|word| invokes(code, word))
            .then_some((index + 1, line))
    })
}

/// Whether `code` holds `word` (a macro's name and its `!`) as a macro call:
/// not the tail of a longer name, followed by a bracket.
fn invokes(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(at, _)| {
        let before = code.get(..at).and_then(|head| head.chars().next_back());
        let after = code
            .get(at + word.len()..)
            .map(str::trim_start)
            .and_then(|tail| tail.chars().next());
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && matches!(after, Some('(' | '[' | '{'))
    })
}

/// Every file under `dir`, but those in `third_party/`, `target/` and `.git`.
fn own_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        let entries =
            fs::read_dir(&at).map_err(|error| Error::new(format!("{}: {error}", at.display())))?;
        for entry in entries {
            let entry = entry.map_err(|error| Error::new(format!("{}: {error}", at.display())))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
            if kind.is_dir() {
                let skipped = at == dir
                    && matches!(
                        entry.file_name().to_str(),
                        Some(VENDORED | "target" | ".git")
                    );
                if !skipped {
                    pending.push(path);
                }
            } else if !kind.is_symlink() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// `third_party/` is `cargo vendor`'s output, the app builds from it alone,
/// it is held to the app's `deny.toml`, and no build script in it runs a
/// compiler.
fn vendored_crates(app: &App, vendored: &Path) -> Result<()> {
    builds_from_it(&app.dir)?;
    let mut crates: Vec<PathBuf> = fs::read_dir(vendored)
        .map_err(|error| Error::new(format!("{}: {error}", vendored.display())))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    crates.sort();
    for one in &crates {
        if !one.is_dir() {
            return Err(Error::new(format!(
                "{}: {VENDORED}/ holds only crates as `cargo vendor` writes them",
                one.display()
            )));
        }
        checksums_hold(one)?;
        no_compiling_build_script(one)?;
    }
    denied_nothing(app)
}

/// The app's `.cargo/config.toml` puts `third_party/` in crates.io's place,
/// as `cargo vendor` says to, so the app builds from it and from nothing
/// fetched.
pub(super) fn builds_from_it(dir: &Path) -> Result<()> {
    let config = dir.join(".cargo/config.toml");
    let text = fs::read_to_string(&config).map_err(|error| {
        Error::new(format!(
            "{}: an app with {VENDORED}/ builds from it, which its .cargo/config.toml says: {error}",
            config.display()
        ))
    })?;
    let replaced = text.contains("[source.crates-io]") && text.contains("replace-with");
    let directory = text.lines().any(|line| {
        let line = line.trim();
        line.starts_with("directory")
            && (line.ends_with(&format!("\"{VENDORED}\""))
                || line.ends_with(&format!("\"{VENDORED}/\"")))
    });
    if replaced && directory {
        Ok(())
    } else {
        Err(Error::new(format!(
            "{}: crates.io is not replaced by the directory \"{VENDORED}\" (`[source.crates-io] \
             replace-with`, and `directory = \"{VENDORED}\"` in the source it names)",
            config.display()
        )))
    }
}

/// A vendored crate's `.cargo-checksum.json` lists every file in it, and
/// each one's SHA-256 is what it says.
pub(super) fn checksums_hold(one: &Path) -> Result<()> {
    let list = one.join(".cargo-checksum.json");
    let text = fs::read_to_string(&list).map_err(|error| {
        Error::new(format!(
            "{}: a vendored crate carries cargo vendor's checksums: {error}",
            list.display()
        ))
    })?;
    let parsed =
        Value::parse(&text).map_err(|why| Error::new(format!("{}: {why}", list.display())))?;
    let Some(Value::Object(files)) = parsed.get("files") else {
        return Err(Error::new(format!("{}: no `files`", list.display())));
    };
    for (name, digest) in files {
        let path = one.join(name);
        let bytes =
            fs::read(&path).map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
        let wanted = digest.as_str().unwrap_or_default();
        if hex(&sha256::digest(&bytes)) != wanted {
            return Err(Error::new(format!(
                "{}: not the file `cargo vendor` wrote (its checksum is not {wanted})",
                path.display()
            )));
        }
    }
    let mut pending = vec![one.to_path_buf()];
    while let Some(at) = pending.pop() {
        for entry in
            fs::read_dir(&at).map_err(|error| Error::new(format!("{}: {error}", at.display())))?
        {
            let path = entry
                .map_err(|error| Error::new(format!("{}: {error}", at.display())))?
                .path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let name = path
                .strip_prefix(one)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if name != ".cargo-checksum.json" && !files.contains_key(&name) {
                return Err(Error::new(format!(
                    "{}: in a vendored crate and not in its checksums",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// Lower-case hex of `bytes`.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A vendored crate's build script, if it has one, names no build
/// dependency of [`COMPILING_BUILD_DEPENDENCIES`] and starts no program.
pub(super) fn no_compiling_build_script(one: &Path) -> Result<()> {
    let manifest = one.join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .map_err(|error| Error::new(format!("{}: {error}", manifest.display())))?;
    let named = build_dependencies(&text);
    if let Some(bad) = named
        .iter()
        .find(|name| COMPILING_BUILD_DEPENDENCIES.contains(&name.as_str()))
    {
        return Err(Error::new(format!(
            "{}: its build script depends on `{bad}`, which runs a compiler or a native build, \
             and no build script of a vendored crate does (docs/APPS.md section 3.2)",
            manifest.display()
        )));
    }
    let script = build_script(&text).map_or_else(|| one.join("build.rs"), |path| one.join(path));
    if !script.is_file() {
        return Ok(());
    }
    let source = fs::read_to_string(&script)
        .map_err(|error| Error::new(format!("{}: {error}", script.display())))?;
    if let Some(word) = STARTS_A_PROGRAM.iter().find(|word| source.contains(*word)) {
        return Err(Error::new(format!(
            "{}: a vendored crate's build script that starts a program ({word}), and none \
             does (docs/APPS.md section 3.2)",
            script.display()
        )));
    }
    Ok(())
}

/// The names of a manifest's build dependencies, in any of the forms `cargo
/// vendor` writes: `[build-dependencies]` and `[build-dependencies.name]`,
/// also under a `target.'...'` table.
pub(super) fn build_dependencies(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            inside = false;
            if let Some((_, after)) = header.split_once("build-dependencies") {
                match after.strip_prefix('.') {
                    Some(name) => names.push(name.trim_matches('"').to_owned()),
                    None if after.is_empty() => inside = true,
                    None => {}
                }
            }
            continue;
        }
        if inside && let Some((key, _)) = line.split_once('=') {
            let key = key.trim().trim_matches('"');
            if !key.is_empty() && !key.starts_with('#') {
                names.push(key.to_owned());
            }
        }
    }
    names
}

/// `[package]`'s `build = "path"`, if the manifest names a build script.
fn build_script(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "build"
        {
            return Some(value.trim().trim_matches('"').to_owned());
        }
    }
    None
}

/// `cargo deny --offline check bans licenses sources` in the app's folder,
/// against its own `deny.toml`: a vendored crate's licence, a banned crate,
/// a source that is not the vendored directory. Advisories need the
/// advisory database, which is fetched: the apps repository's CI checks
/// them, and the build fetches nothing.
fn denied_nothing(app: &App) -> Result<()> {
    let policy = app.dir.join("deny.toml");
    if !policy.is_file() {
        return Err(Error::new(format!(
            "{}: an app with {VENDORED}/ keeps its own deny.toml",
            policy.display()
        )));
    }
    let mut command = Command::new(cargo::cargo());
    let _ = command.current_dir(&app.dir).args([
        "deny",
        "--offline",
        "check",
        "bans",
        "licenses",
        "sources",
    ]);
    cargo::run(command, &format!("{}: cargo deny", app.recipe.package.name))
}

#[cfg(test)]
mod tests {
    use super::{assembly_line, build_dependencies, builds_from_it, checksums_hold};
    use super::{no_assembly, no_compiling_build_script};

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("xtask-app-rules-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `name` called with `rest`, put together here so that this file holds
    /// no call itself, for the tree's own `check-asm-budget.py` to count.
    fn call(name: &str, rest: &str) -> String {
        format!("{name}!{rest}")
    }

    #[test]
    fn assembly_is_found_where_it_is_written_and_only_there() {
        let line = format!("    unsafe {{ {} }}", call("core::arch::asm", "(\"nop\")"));
        let text = format!("fn f() {{\n{line}\n}}\n");
        assert_eq!(assembly_line(&text), Some((2, line.as_str())));
        assert!(assembly_line(&call("global_asm", "(\"\");")).is_some());
        assert!(assembly_line(&call("naked_asm", " {}")).is_some());
        assert!(assembly_line(&format!("// {} in a comment", call("asm", "(\"nop\")"))).is_none());
        assert!(assembly_line(&call("my_asm", "(\"x\")")).is_none());
        assert!(assembly_line("let asm = 1; let x = asm != 2;").is_none());
    }

    #[test]
    fn an_apps_own_assembly_is_refused_and_a_vendored_crates_is_not_read() {
        let dir = scratch("asm");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("third_party/lowlevel/src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            dir.join("third_party/lowlevel/src/lib.rs"),
            format!("{};\n", call("core::arch::global_asm", "(\"nop\")")),
        )
        .unwrap();
        no_assembly(&dir).expect("the vendored crate's assembly is not the app's");
        std::fs::write(
            dir.join("src/fast.rs"),
            format!("{};\n", call("core::arch::asm", "(\"nop\")")),
        )
        .unwrap();
        let error = no_assembly(&dir).expect_err("the app's own");
        assert!(error.to_string().contains("fast.rs:1"), "{error}");
        std::fs::remove_file(dir.join("src/fast.rs")).unwrap();
        std::fs::write(dir.join("src/start.S"), "nop\n").unwrap();
        assert!(no_assembly(&dir).is_err(), "an assembly file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_vendored_directory_must_replace_crates_io() {
        let dir = scratch("config");
        assert!(builds_from_it(&dir).is_err(), "no config");
        std::fs::create_dir_all(dir.join(".cargo")).unwrap();
        std::fs::write(
            dir.join(".cargo/config.toml"),
            "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n\
             [source.vendored-sources]\ndirectory = \"elsewhere\"\n",
        )
        .unwrap();
        assert!(builds_from_it(&dir).is_err(), "another directory");
        std::fs::write(
            dir.join(".cargo/config.toml"),
            "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n\
             [source.vendored-sources]\ndirectory = \"third_party\"\n",
        )
        .unwrap();
        builds_from_it(&dir).expect("cargo vendor's own words");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vendored_crate_is_what_its_checksums_say() {
        let dir = scratch("checksums");
        std::fs::write(dir.join("lib.rs"), "pub fn f() {}\n").unwrap();
        // SHA-256 of "pub fn f() {}\n".
        let digest = super::hex(&crate::sha256::digest(b"pub fn f() {}\n"));
        std::fs::write(
            dir.join(".cargo-checksum.json"),
            format!("{{\"files\":{{\"lib.rs\":\"{digest}\"}},\"package\":\"00\"}}"),
        )
        .unwrap();
        checksums_hold(&dir).expect("as vendored");
        std::fs::write(dir.join("lib.rs"), "pub fn g() {}\n").unwrap();
        let error = checksums_hold(&dir).expect_err("a changed file");
        assert!(error.to_string().contains("not the file"), "{error}");
        std::fs::write(dir.join("lib.rs"), "pub fn f() {}\n").unwrap();
        std::fs::write(dir.join("extra.rs"), "").unwrap();
        let error = checksums_hold(&dir).expect_err("a file added");
        assert!(
            error.to_string().contains("not in its checksums"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_dependencies_are_read_in_every_form() {
        let text = "[package]\nname = \"x\"\n\n[build-dependencies]\ncc = \"1\"\n\
                    \"serde\" = { version = \"1\" }\n\n[build-dependencies.cmake]\nversion = \"0.1\"\n\n\
                    [target.'cfg(unix)'.build-dependencies]\nautocfg = \"1\"\n\n[dependencies]\nlibc = \"0.2\"\n";
        assert_eq!(
            build_dependencies(text),
            ["cc", "serde", "cmake", "autocfg"]
        );
    }

    #[test]
    fn a_build_script_that_compiles_is_refused() {
        let dir = scratch("build");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        no_compiling_build_script(&dir).expect("no build script");
        std::fs::write(
            dir.join("build.rs"),
            "fn main() { println!(\"cargo:rustc-cfg=fast\"); }\n",
        )
        .unwrap();
        no_compiling_build_script(&dir).expect("a build script that says a cfg");
        std::fs::write(
            dir.join("build.rs"),
            "fn main() { std::process::Command::new(\"gcc\"); }\n",
        )
        .unwrap();
        assert!(no_compiling_build_script(&dir).is_err(), "it starts gcc");
        std::fs::write(dir.join("build.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"x\"\n\n[build-dependencies]\ncc = \"1\"\n",
        )
        .unwrap();
        let error = no_compiling_build_script(&dir).expect_err("cc");
        assert!(error.to_string().contains("`cc`"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
