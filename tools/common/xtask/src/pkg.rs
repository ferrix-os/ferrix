//! The package manager, `/bin/pkg` (`src/user/system/linux/pkg`,
//! `docs/APPS.md` §7): built for an architecture, carried by the images a
//! person runs, and `cargo xtask test-pkg`, the boot that has it install,
//! run and remove an app.
//!
//! The boot runs zinc as init with `pkg`, the stat service's package as
//! `build-apps` makes it, and three packages made here: `pkg-base`, the
//! `pkg-user` that depends on it, and `pkg-base` with one byte of a file
//! changed after its record was written. It requires the stat service
//! installed, run and removed again, and each refusal said: the changed
//! package, `pkg-user` without what it depends on, and `pkg-base`'s removal
//! while `pkg-user` needs it. Each refusal is a negative control of the check
//! behind it, and the installs that go through show the same checks pass a
//! good package.
//!
//! Then the repositories of `docs/UPDATES.md` §2.4, directories in the
//! boot's root: `pkg update` accepts an index, `pkg newer` names the
//! security fix waiting with its advisory, `pkg upgrade` puts it in place
//! with the package the upgrade needs, and an older index, another index of
//! the accepted sequence, a file whose digest is not the index's, an index
//! signed by a key `pkg` does not trust, a package signed as another, an
//! unsigned index and package, a dependency no one has, and an index one
//! byte changed under its good signature are refused,
//! each beside the run that passes. A replacement with something in the
//! way of a file being set aside is refused with nothing changed, and a
//! transaction left half done (its journal written by the script) is undone
//! by the next `pkg`. The repositories are signed with two
//! throwaway development keys the run makes and deletes ([`Signer`]), and
//! the boot's `pkg` is built trusting one of them.

use std::path::PathBuf;

use ferrix_pkg::index::{self, Index};
use ferrix_pkg::manifest;
use ferrix_pkg::record::{self, Installed, Record};

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::ports::{Content, File};
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, qemu, shell, zinc};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "test-pkg",
        help_at: 230,
        help: &[
            "test-pkg      Boot with pkg, the package manager, and require it to install, run and remove the stat",
            "              service, to replace a package with its next version and back (`pkg install --replace`),",
            "              and to refuse a changed package or replacement, a missing dependency and a needed removal;",
            "              then to upgrade from a signed repository it serves itself, with a security fix, and refuse an",
            "              older index, a wrong digest, a bad or missing signature, a dependency nobody has and an index",
            "              changed under its signature",
            "              (docs/UPDATES.md)",
        ],
        run,
    },
    Task {
        name: "install-app",
        help_at: 240,
        help: &[
            "install-app   Build the app --app NAME for this machine and put it in the running system in the place of",
            "              the version installed, with `pkg install --replace` (on Ferrix, as root; --to DIR installs",
            "              into the root at DIR instead, which is the only way it runs on another system)",
        ],
        run,
    },
];

/// The workspace.
const DIR: &str = "src/user/system/linux/pkg";
/// Where the program goes.
pub(crate) const PROGRAM: &str = "bin/pkg";

/// The anchors file, whose `[development.*]` anchors of kind `package` a
/// development image's `pkg` trusts (`docs/PACKAGES.md` §3.1).
const ANCHORS_FILE: &str = "tools/common/data/signing-anchors.toml";

/// Build `pkg` for `arch`, or `None` where there is no musl target: the
/// one an image carries, trusting [`image_anchors`].
///
/// # Errors
///
/// A build that fails, an anchors file that does not read, or a `pkg`
/// built trusting a key whose bytes it does not hold ([`holds_its_anchors`]).
pub(crate) fn build(arch: Arch) -> Result<Option<PathBuf>> {
    let Some(anchors) = image_anchors()? else {
        return build_trusting(arch, None, "pkg");
    };
    let built = build_trusting(arch, Some(&anchors), "pkg-anchored")?;
    if let Some(program) = &built {
        holds_its_anchors(&read(program)?, &anchors)?;
    }
    Ok(built)
}

/// That `program`, a `pkg` built trusting `anchors`, holds each one's tree
/// root whole, as the claimed-image scan looks for it
/// (`crate::signing::refuse_development_anchors_at`): what keeps a
/// development image's `pkg` out of a claimed image is that scan, so a
/// layout it could not see is refused here rather than trusted (ledger
/// 12858 K2).
///
/// # Errors
///
/// A key whose bytes the scan does not find in `program`.
fn holds_its_anchors(program: &[u8], anchors: &str) -> Result<()> {
    for anchor in crate::repo::anchors_of(anchors)? {
        let root = anchor.public_key.get(28..).unwrap_or_default().to_vec();
        let name = format!("{:#06x}", anchor.id);
        let keys = [(name.clone(), root)];
        if crate::signing::refuse_development_anchors_at("present", "pkg", program, &keys).is_ok() {
            return Err(Error::new(format!(
                "pkg was built trusting the package key {name}, and the claimed-image scan does \
                 not find the key's bytes in it: an image of a claimed profile holding this pkg \
                 would not be refused"
            )));
        }
    }
    Ok(())
}

/// `FERRIX_PKG_ANCHORS` for this run's image: [`image_anchors_for`] its
/// level. A run whose flags do not resolve is taken as claimed, so its
/// `pkg` trusts nothing: the choice fails closed.
fn image_anchors() -> Result<Option<String>> {
    let level =
        crate::flags::this_run().map_or_else(|_| "present".to_owned(), |run| run.level.clone());
    let path = paths::workspace_root().join(ANCHORS_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
    image_anchors_for(&level, &text)
}

/// The development package anchors of the anchors file, in
/// `FERRIX_PKG_ANCHORS`'s form: what a development image's `pkg` trusts, and
/// what `repo-build` and `repo-check` hold a repository to
/// ([`crate::repo`]).
///
/// # Errors
///
/// A file that does not read or parse, or one with no development package
/// anchor.
pub(crate) fn development_anchors() -> Result<String> {
    let path = paths::workspace_root().join(ANCHORS_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
    image_anchors_for("none", &text)?.ok_or_else(|| {
        Error::new(format!(
            "{ANCHORS_FILE} has no development package anchor ([development.*], kind \"package\")"
        ))
    })
}

/// The package anchors an image of `level` gives its `pkg`, from the
/// anchors file's `text`: every `[development.*]` anchor of kind `package`
/// for level `none`, and none for any claimed level (the customer's
/// decision of 2026-12-24: development images alone trust a package key).
/// `[release.*]` is never read for one; `check-signing-anchors.py` refuses
/// a package anchor there.
///
/// # Errors
///
/// A text that does not parse, or a package anchor without an integer id
/// or a key.
fn image_anchors_for(level: &str, text: &str) -> Result<Option<String>> {
    if level != "none" {
        return Ok(None);
    }
    let file = crate::flags::toml::parse(ANCHORS_FILE, text)?;
    let mut out = Vec::new();
    for (name, anchor) in file
        .get("development")
        .map(crate::flags::toml::Value::entries)
        .unwrap_or(&[])
    {
        if anchor
            .get("kind")
            .and_then(crate::flags::toml::Value::as_str)
            != Some("package")
        {
            continue;
        }
        let Some(crate::flags::toml::Value::Int(id)) = anchor.get("anchor_id") else {
            return Err(Error::new(format!(
                "{ANCHORS_FILE}: [development.{name}] has no integer anchor_id"
            )));
        };
        let key = anchor
            .get("public_key")
            .and_then(crate::flags::toml::Value::as_str)
            .ok_or_else(|| {
                Error::new(format!(
                    "{ANCHORS_FILE}: [development.{name}] has no public_key"
                ))
            })?;
        out.push(format!("{id:#x}:{key}"));
    }
    Ok((!out.is_empty()).then(|| out.join(" ")))
}

/// `pkg`, trusting the package anchors `anchors` names
/// (`FERRIX_PKG_ANCHORS`, `src/user/system/linux/pkg/build.rs`), built in
/// the target directory `dir` beneath this run's, so that builds trusting
/// different anchors do not rebuild each other.
fn build_trusting(arch: Arch, anchors: Option<&str>, dir: &str) -> Result<Option<PathBuf>> {
    let Some(target) = zinc::target(arch) else {
        println!("  pkg is not built for {arch} yet");
        return Ok(None);
    };
    let target_dir = paths::target_dir().join(dir);
    let program = target_dir.join(target).join("release").join("pkg");
    crate::builds::Build::guest(
        arch,
        format!("cargo build (pkg) --target {target}"),
        paths::workspace_root().join(DIR),
    )
    .args(["build", "--release", "--target", target])
    .env("CARGO_TARGET_DIR", &target_dir)
    // As an app's: RUSTFLAGS replaces the flags every config file up the
    // tree would merge, and rust-lld is the whole toolchain with the musl
    // targets' own C runtime.
    .env("RUSTFLAGS", zinc::RUSTFLAGS)
    .env(&crate::apps::linker_variable(target), "rust-lld")
    .env("FERRIX_PKG_ANCHORS", anchors.unwrap_or_default())
    .output(&program)
    .run()?;
    Ok(Some(program))
}

/// Whether this run's profile carries the package manager: its image key
/// `packages` is `development` (docs/BUILD-FLAGS.md §3.1; ledger 12854 P1,
/// 12855 H4). Which keys it trusts is the level's to say ([`image_anchors`]).
///
/// # Errors
///
/// A profile that does not read.
pub(crate) fn carries_it() -> Result<bool> {
    Ok(crate::flags::image_value("packages")? == "development")
}

/// What an image carries for the package manager on `arch`: `/bin/pkg`,
/// where the profile carries it ([`carries_it`]), and nothing elsewhere.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn carried(arch: Arch) -> Result<Vec<File>> {
    if !carries_it()? {
        println!("  no package manager: this profile has packages = \"absent\"");
        return Ok(Vec::new());
    }
    let Some(program) = build(arch)? else {
        return Ok(Vec::new());
    };
    Ok(vec![File {
        path: PROGRAM.to_owned(),
        mode: 0o755,
        content: Content::Bytes(read(&program)?),
    }])
}

fn read(path: &std::path::Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|error| Error::new(format!("reading {}: {error}", path.display())))
}

/// Where the boot's packages are.
const PACKAGES: &str = "var/lib/pkg-test";

/// A package of `name`, built for `arch`, depending on `depends`, holding
/// one line of text at `bin/<name>`: the boot reads it rather than runs it,
/// since its image has no `/bin/sh` for a script.
fn made(name: &str, depends: &[&str], arch: Arch) -> Result<Vec<u8>> {
    made_at(name, "1.0", "here", None, depends, arch)
}

/// [`made`], of `version`, its line saying `says`, and with `extra` a
/// second file, `bin/<extra>`, saying the same.
fn made_at(
    name: &str,
    version: &str,
    says: &str,
    extra: Option<&str>,
    depends: &[&str],
    arch: Arch,
) -> Result<Vec<u8>> {
    Ok(made_with(name, version, says, extra, depends, arch)?.1)
}

/// [`made_at`], and the package's record.
fn made_with(
    name: &str,
    version: &str,
    says: &str,
    extra: Option<&str>,
    depends: &[&str],
    arch: Arch,
) -> Result<(Record, Vec<u8>)> {
    let depends: Vec<String> = depends.iter().map(|name| format!("\"{name}\"")).collect();
    let text = format!(
        "[package]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"test-pkg's {name}\"\nlicense = \"MIT\"\n\
         abi = \"linux\"\narches = [\"{arch}\"]\ndepends = [{}]\n\n\
         [[package.files]]\nfrom = \"{name}\"\nto = \"bin/{name}\"\nmode = \"755\"\n",
        depends.join(", "),
        arch = arch.name()
    );
    let mut package = manifest::recipe(&text)
        .map_err(|error| Error::new(format!("test-pkg's {name}: {error}")))?
        .package;
    package.arches = vec![arch.name().to_owned()];
    let script = format!("{name}: {says}\n").into_bytes();
    let mut files: Vec<File> = std::iter::once(name)
        .chain(extra)
        .map(|file| File {
            path: format!("bin/{file}"),
            mode: 0o755,
            content: Content::Bytes(script.clone()),
        })
        .collect();
    let record = Record {
        package,
        files: files
            .iter()
            .map(|file| Installed::of(&file.path, 0o755, &script))
            .collect(),
    };
    files.push(File {
        path: record::path(name),
        mode: 0o644,
        content: Content::Bytes(record::render(&record).into_bytes()),
    });
    let bytes = initramfs::package(&files)?;
    Ok((record, bytes))
}

/// `pkg-conf` of `version`: its program, and its configuration file
/// `etc/pkg-conf.conf`, whose one line says `says` (`docs/PACKAGES.md`
/// §3.4).
fn made_config(version: &str, says: &str, arch: Arch) -> Result<Vec<u8>> {
    let text = format!(
        "[package]\nname = \"pkg-conf\"\nversion = \"{version}\"\ndescription = \"test-pkg's pkg-conf\"\n\
         license = \"MIT\"\nabi = \"linux\"\narches = [\"{arch}\"]\nconfig = [\"etc/pkg-conf.conf\"]\n\n\
         [[package.files]]\nfrom = \"pkg-conf\"\nto = \"bin/pkg-conf\"\nmode = \"755\"\n\n\
         [[package.files]]\nfrom = \"pkg-conf.conf\"\nto = \"etc/pkg-conf.conf\"\nmode = \"644\"\n",
        arch = arch.name()
    );
    let mut package = manifest::recipe(&text)
        .map_err(|error| Error::new(format!("test-pkg's pkg-conf: {error}")))?
        .package;
    package.arches = vec![arch.name().to_owned()];
    let program = format!("pkg-conf: {version}\n").into_bytes();
    let conf = format!("pkg-conf: {says}\n").into_bytes();
    let record = Record {
        package,
        files: vec![
            Installed::of("bin/pkg-conf", 0o755, &program),
            Installed::of("etc/pkg-conf.conf", 0o644, &conf),
        ],
    };
    let files = vec![
        File {
            path: "bin/pkg-conf".to_owned(),
            mode: 0o755,
            content: Content::Bytes(program),
        },
        File {
            path: "etc/pkg-conf.conf".to_owned(),
            mode: 0o644,
            content: Content::Bytes(conf),
        },
        File {
            path: record::path("pkg-conf"),
            mode: 0o644,
            content: Content::Bytes(record::render(&record).into_bytes()),
        },
    ];
    initramfs::package(&files)
}

/// Where the boot's repositories are (`docs/UPDATES.md` §2.4): one
/// directory each, `<arch>/index.toml` and the package files it names.
const REPOSITORIES: &str = "srv/pkg-repo";

/// The advisory of the security fix in the boot's repository.
const ADVISORY: &str = "FXSA-2026-0001: test-pkg's pkg-base 1.0 fixed in 1.1";

/// The anchor id of `test-pkg`'s throwaway package keys: a development id
/// (`docs/SIGNING.md` §6.4) that `signing-anchors.toml` gives no key.
const ANCHOR: &str = "0x8f00";

/// `test-pkg`'s throwaway development keys (`docs/UPDATES.md` §2.2): two
/// H10 package keys, `good`, whose anchor the boot's `pkg` is built with,
/// and `other`, which no `pkg` trusts, made by the soft signer in a
/// directory of their own outside any git tree, for one run, and deleted
/// with it. The manifests they sign are kept by what they cover, since the
/// repositories share most of their files.
struct Signer {
    dir: PathBuf,
    good: String,
    signed: std::collections::HashMap<(String, String, u32, Vec<u8>), Vec<u8>>,
}

impl Signer {
    fn new() -> Result<Signer> {
        let dir = Signer::directory()?;
        let mut signer = Signer {
            dir,
            good: String::new(),
            signed: std::collections::HashMap::new(),
        };
        signer.good = signer.softsign(&["keygen", "good", "--height", "10"])?;
        let _ = signer.softsign(&["keygen", "other", "--height", "10"])?;
        Ok(signer)
    }

    /// A directory of this run's own for the keys, made here and nowhere
    /// else (only its owner may enter it on Unix): a name already taken,
    /// by an earlier run or by anyone who guessed it, is passed over, never
    /// used or removed.
    fn directory() -> Result<PathBuf> {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            let _ = builder.mode(0o700);
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.subsec_nanos())
            .unwrap_or_default();
        for attempt in 0..64u32 {
            let dir = std::env::temp_dir().join(format!(
                "ferrix-test-pkg-keys-{}-{now:08x}-{attempt}",
                std::process::id()
            ));
            match builder.create(&dir) {
                Ok(()) => return Ok(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(Error::new(format!(
                        "test-pkg: making {}: {error}",
                        dir.display()
                    )));
                }
            }
        }
        Err(Error::new(
            "test-pkg: every name tried for the key directory was taken",
        ))
    }

    /// The soft signer's answer to `args`, on this run's keys.
    fn softsign(&self, args: &[&str]) -> Result<String> {
        let out = std::process::Command::new(cargo::cargo())
            .current_dir(paths::workspace_root())
            .args(["run", "-q", "--release", "-p", "ferrix-softsign", "--"])
            .args(args)
            .arg("--dir")
            .arg(&self.dir)
            .output()
            .map_err(|error| Error::new(format!("running the soft signer: {error}")))?;
        if !out.status.success() {
            return Err(Error::new(format!(
                "test-pkg: the soft signer refused {args:?}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// `FERRIX_PKG_ANCHORS` for the boot's `pkg`: `good`'s anchor.
    fn anchors(&self) -> String {
        format!("{ANCHOR}:{}", self.good)
    }

    /// The package manifest of `payload` as `subject`'s, of
    /// `security_version`, for `arch`, signed by `key`.
    fn sign(
        &mut self,
        key: &str,
        subject: &str,
        security_version: u32,
        arch: Arch,
        payload: &[u8],
    ) -> Result<Vec<u8>> {
        let id = (
            key.to_owned(),
            subject.to_owned(),
            security_version,
            index::sha256(payload).to_vec(),
        );
        if let Some(block) = self.signed.get(&id) {
            return Ok(block.clone());
        }
        let (arch_byte, family) = match arch {
            Arch::X86_64 => ("1", "0x0101"),
            Arch::AArch64 => ("2", "0x0201"),
            Arch::Armv7a => ("3", "0x0301"),
            Arch::Riscv64 => ("4", "0x0401"),
        };
        let input = self.dir.join("payload");
        let output = self.dir.join("manifest");
        std::fs::write(&input, payload)?;
        let version = security_version.to_string();
        let _ = self.softsign(&[
            "sign",
            key,
            "--kind",
            "package",
            "--anchor-id",
            ANCHOR,
            "--profile",
            "255",
            "--arch",
            arch_byte,
            "--family",
            family,
            "--security-version",
            &version,
            "--subject",
            subject,
            "--label",
            "test-pkg",
            "--payload",
            &input.to_string_lossy(),
            "--out",
            &output.to_string_lossy(),
        ])?;
        let block = read(&output)?;
        let _ = self.signed.insert(id, block.clone());
        Ok(block)
    }
}

impl Drop for Signer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// How one of the boot's repositories is signed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signed {
    /// Every file by `good`, as it should be.
    Good,
    /// The index by `other`, and one package (`name version`) signed by
    /// `good` as another package's.
    Badly(&'static str),
    /// Nothing.
    Not,
}

/// One of the boot's repositories: its directory, its index's sequence,
/// its packages, the one version (`name version`) marked a security fix,
/// a file whose one byte is changed after the index named it, and how it
/// is signed.
struct Repository<'a> {
    dir: &'a str,
    sequence: u64,
    packages: Vec<&'a (Record, Vec<u8>)>,
    security: Option<&'a str>,
    tamper: Option<&'a str>,
    signed: Signed,
}

/// `repository`'s files, under [`REPOSITORIES`], each with its signature.
fn repository_files(
    arch: Arch,
    repository: &Repository<'_>,
    signer: &mut Signer,
) -> Result<Vec<File>> {
    let at = format!("{REPOSITORIES}/{}/{}", repository.dir, arch.name());
    let mut files = Vec::new();
    let file = |path: String, bytes: Vec<u8>| File {
        path,
        mode: 0o644,
        content: Content::Bytes(bytes),
    };
    let mut entries = Vec::new();
    for (record, bytes) in &repository.packages {
        let mut entry = index::entry_of(record, bytes);
        let named = format!("{} {}", entry.name, entry.version);
        if repository.security == Some(named.as_str()) {
            entry.security = true;
            entry.advisory = Some(ADVISORY.to_owned());
        }
        let subject = match repository.signed {
            Signed::Badly(misnamed) if misnamed == named => "pkg-other",
            _ => entry.name.as_str(),
        };
        if repository.signed != Signed::Not {
            let block = signer.sign("good", subject, 0, arch, bytes)?;
            files.push(file(format!("{at}/{}.fxsig", entry.file), block));
        }
        let mut bytes = bytes.clone();
        if repository.tamper == Some(named.as_str()) {
            // One byte of its program changed, the length kept: only the
            // digest can tell.
            bytes = initramfs::with_files_changed(&bytes, |name, data| {
                let mut data = data.to_vec();
                if let Some(first) = data.first_mut().filter(|_| name.starts_with("bin/")) {
                    *first ^= 0x20;
                }
                Ok(Some(data))
            })?;
        }
        files.push(file(format!("{at}/{}", entry.file), bytes));
        entries.push(entry);
    }
    let text = index::render(&Index {
        arch: arch.name().to_owned(),
        sequence: repository.sequence,
        entries,
    })
    .into_bytes();
    let sequence = u32::try_from(repository.sequence).unwrap_or(u32::MAX);
    let key = match repository.signed {
        Signed::Good => Some("good"),
        Signed::Badly(_) => Some("other"),
        Signed::Not => None,
    };
    if let Some(key) = key {
        let block = signer.sign(key, ":index", sequence, arch, &text)?;
        files.push(file(format!("{at}/index.toml.fxsig"), block));
    }
    files.push(file(format!("{at}/index.toml"), text));
    Ok(files)
}

/// The boot's repositories: `good`, index 2, whose pkg-base 1.1 is a
/// security fix and whose pkg-user 2.0 needs it and pkg-lib, which is not
/// installed; `older`, index 1; `same-sequence`, another index 2;
/// `bad-digest`, `good` with pkg-base 1.1's program changed after its
/// index was written; `bad-signature`, `good` with the index signed by a
/// key no `pkg` trusts and pkg-base 1.1 signed as another package;
/// `unsigned`, `good` with no signatures; `missing`, index 3, whose
/// pkg-user 3.0 needs a package no one has; and `changed-index`, `missing`
/// as index 4 with one byte of its index changed under its signature.
fn repositories(arch: Arch, signer: &mut Signer) -> Result<Vec<File>> {
    let base = made_with("pkg-base", "1.0", "here", None, &[], arch)?;
    let fixed = made_with("pkg-base", "1.1", "fixed", None, &[], arch)?;
    let user = made_with("pkg-user", "1.0", "here", None, &["pkg-base"], arch)?;
    let user2 = made_with(
        "pkg-user",
        "2.0",
        "two",
        None,
        &["pkg-base >= 1.1", "pkg-lib"],
        arch,
    )?;
    let user3 = made_with("pkg-user", "3.0", "three", None, &["pkg-gone"], arch)?;
    let lib = made_with("pkg-lib", "1.0", "here", None, &[], arch)?;
    let web = made_with("pkg-base", "1.2", "web", None, &[], arch)?;
    let by_name = made_with("pkg-web", "1.0", "named", None, &["pkg-weblib"], arch)?;
    let by_name_lib = made_with("pkg-weblib", "1.0", "named", None, &[], arch)?;
    let good = || vec![&base, &fixed, &user, &user2, &lib];
    let like_good = |dir, tamper, signed| Repository {
        dir,
        sequence: 2,
        packages: good(),
        security: Some("pkg-base 1.1"),
        tamper,
        signed,
    };
    let mut files = Vec::new();
    for repository in [
        like_good("good", None, Signed::Good),
        Repository {
            dir: "older",
            sequence: 1,
            packages: vec![&base, &user],
            security: None,
            tamper: None,
            signed: Signed::Good,
        },
        Repository {
            dir: "same-sequence",
            sequence: 2,
            packages: vec![&base, &user],
            security: None,
            tamper: None,
            signed: Signed::Good,
        },
        like_good("bad-digest", Some("pkg-base 1.1"), Signed::Good),
        like_good("bad-signature", None, Signed::Badly("pkg-base 1.1")),
        like_good("unsigned", None, Signed::Not),
        Repository {
            dir: "missing",
            sequence: 3,
            packages: vec![&base, &fixed, &user2, &user3, &lib],
            security: Some("pkg-base 1.1"),
            tamper: None,
            signed: Signed::Good,
        },
        // Served over HTTP by the host as well (`serve`): index 5, with
        // pkg-base 1.2, which only this repository has, and pkg-web, which
        // is installed by name with pkg-weblib, which it needs.
        Repository {
            dir: "web",
            sequence: 5,
            packages: vec![&base, &fixed, &web, &user2, &lib, &by_name, &by_name_lib],
            security: None,
            tamper: None,
            signed: Signed::Good,
        },
    ] {
        files.extend(repository_files(arch, &repository, signer)?);
    }
    // `changed-index`: `missing` as index 4, signed, then one byte of its
    // advisory changed. The length, the sequence and the syntax are kept,
    // so only the signature's digest of the index can tell.
    let changed = Repository {
        dir: "changed-index",
        sequence: 4,
        packages: vec![&base, &fixed, &user2, &user3, &lib],
        security: Some("pkg-base 1.1"),
        tamper: None,
        signed: Signed::Good,
    };
    for mut file in repository_files(arch, &changed, signer)? {
        if file.path.ends_with("/index.toml")
            && let Content::Bytes(bytes) = &mut file.content
        {
            let text = String::from_utf8_lossy(bytes).replace("FXSA-2026-0001", "FXSA-2026-0002");
            *bytes = text.into_bytes();
        }
        files.push(file);
    }
    Ok(files)
}

/// What the boot's shell runs. Each check echoes `pkg-test: ok <what>`.
const SCRIPT: &str = r#"PATH=/bin:/sbin:/usr/bin
export PATH
P=/var/lib/pkg-test
echo "pkg-test: started"
pkg install $P/statd.fxpkg && echo "pkg-test: ok installed"
pkg list | while read -r line; do case "$line" in statd*) echo "pkg-test: ok listed";; esac; done
pkg info statd | while read -r line; do case "$line" in '/sbin/ferrix-statd '*) echo "pkg-test: ok info";; esac; done
ferrix-statd --seconds 1 | while read -r line; do case "$line" in FERRIX-STAT-END*) echo "pkg-test: ok ran";; esac; done
pkg remove statd && echo "pkg-test: ok removed"
ferrix-statd --seconds 1 || echo "pkg-test: ok gone"
pkg list | while read -r line; do case "$line" in statd*) echo "pkg-test: still listed";; esac; done
pkg install $P/changed.fxpkg || echo "pkg-test: ok refused a changed file"
read -r line < /bin/pkg-base || echo "pkg-test: ok nothing of it went in"
pkg install $P/user.fxpkg || echo "pkg-test: ok refused a missing dependency"
pkg install $P/user.fxpkg $P/base.fxpkg && echo "pkg-test: ok installed together"
read -r line < /bin/pkg-user && case "$line" in 'pkg-user: here') echo "pkg-test: ok user is there";; esac
pkg install $P/base2.fxpkg || echo "pkg-test: ok refused an installed package without --replace"
pkg install --replace $P/changed2.fxpkg || echo "pkg-test: ok refused a changed replacement"
read -r line < /bin/pkg-base && case "$line" in 'pkg-base: here') echo "pkg-test: ok the old version stayed";; esac
pkg install --replace $P/base2.fxpkg && echo "pkg-test: ok replaced"
read -r line < /bin/pkg-base && case "$line" in 'pkg-base: two') echo "pkg-test: ok the new version is there";; esac
read -r line < /bin/pkg-base-two && echo "pkg-test: ok its new file is there"
pkg list | while read -r line; do case "$line" in 'pkg-base '*' 2.0 '*) echo "pkg-test: ok listed as 2.0";; esac; done
read -r line < /bin/pkg-user && echo "pkg-test: ok what depends on it stayed"
pkg install --replace $P/base.fxpkg && echo "pkg-test: ok replaced back"
read -r line < /bin/pkg-base-two || echo "pkg-test: ok the newer version's own file went with it"
pkg remove pkg-base || echo "pkg-test: ok refused removing a dependency"
pkg remove pkg-user && pkg remove pkg-base && echo "pkg-test: ok removed both"
R=/srv/pkg-repo
pkg install $P/base.fxpkg $P/user.fxpkg && echo "pkg-test: ok installed for the repository"
pkg newer || echo "pkg-test: ok newer wants an accepted index"
pkg update --repo $R/good && echo "pkg-test: ok accepted index 2"
pkg newer | while read -r line; do case "$line" in 'pkg-base 1.0 -> 1.1  (security)') echo "pkg-test: ok newer named the security fix";; 'security fix in 1.1: FXSA-2026-0001: '*) echo "pkg-test: ok newer gave its advisory";; 'pkg-user 1.0 -> 2.0') echo "pkg-test: ok newer named pkg-user 2.0";; esac; done
pkg update --repo $R/older 2>&1 | while read -r line; do case "$line" in *'index: it is older than the one accepted (BelowFloor): refused') echo "pkg-test: ok refused an older index";; esac; done
pkg update --repo $R/same-sequence 2>&1 | while read -r line; do case "$line" in *'index 2 is not the index 2 accepted before: refused') echo "pkg-test: ok refused another index 2";; esac; done
pkg upgrade --repo $R/bad-digest 2>&1 | while read -r line; do case "$line" in *'its SHA-256 differs): refused') echo "pkg-test: ok refused a wrong digest";; esac; done
pkg update --repo $R/bad-signature 2>&1 | while read -r line; do case "$line" in *'index: its signature does not verify (BadSignature): refused') echo "pkg-test: ok refused an index signed by another key";; esac; done
pkg update --repo $R/unsigned 2>&1 | while read -r line; do case "$line" in *'index has no signature, index.toml.fxsig: refused') echo "pkg-test: ok refused an unsigned index";; esac; done
pkg upgrade --repo $R/bad-signature 2>&1 | while read -r line; do case "$line" in *'pkg-base 1.1: it is signed for something else (WrongSubject): refused') echo "pkg-test: ok refused another package's signature";; esac; done
pkg upgrade --repo $R/unsigned 2>&1 | while read -r line; do case "$line" in *'pkg-base 1.1 has no signature, '*) echo "pkg-test: ok refused an unsigned package";; esac; done
read -r line < /bin/pkg-base && case "$line" in 'pkg-base: here') echo "pkg-test: ok the refused upgrade changed nothing";; esac
read -r line < /bin/pkg-lib || echo "pkg-test: ok nothing it needed went in"
pkg upgrade --repo $R/good && echo "pkg-test: ok upgraded"
read -r line < /bin/pkg-base && case "$line" in 'pkg-base: fixed') echo "pkg-test: ok the security fix is in";; esac
read -r line < /bin/pkg-user && case "$line" in 'pkg-user: two') echo "pkg-test: ok pkg-user is 2.0";; esac
read -r line < /bin/pkg-lib && echo "pkg-test: ok what it needs came with it"
pkg newer | while read -r line; do case "$line" in 'pkg: every package is the newest of index 2') echo "pkg-test: ok up to date";; esac; done
pkg update --repo $R/missing && echo "pkg-test: ok accepted index 3"
pkg upgrade --repo $R/missing 2>&1 | while read -r line; do case "$line" in *'pkg-user 3.0 needs pkg-gone, which neither this root nor the repository has') echo "pkg-test: ok refused a dependency nobody has";; esac; done
read -r line < /bin/pkg-user && case "$line" in 'pkg-user: two') echo "pkg-test: ok pkg-user stayed 2.0";; esac
echo "pkg-user: in the way" > /bin/pkg-user.pkg-old
pkg install --replace $P/user.fxpkg 2>&1 | while read -r line; do case "$line" in *'/bin/pkg-user.pkg-old is in the way of /bin/pkg-user being set aside: refused, nothing changed') echo "pkg-test: ok refused a replacement with something in the way";; esac; done
read -r line < /bin/pkg-user && case "$line" in 'pkg-user: two') echo "pkg-test: ok the refused replacement changed nothing";; esac
echo "pkg transaction 1" > /var/lib/pkg/transaction
echo "swapping" >> /var/lib/pkg/transaction
echo "n bin/pkg-stray" >> /var/lib/pkg/transaction
echo "pkg-stray: half put down" > /bin/pkg-stray
pkg update --repo $R/missing | while read -r line; do case "$line" in 'pkg: undid a transaction that stopped before it was done') echo "pkg-test: ok pkg undid a stopped transaction";; esac; done
read -r line < /bin/pkg-stray || echo "pkg-test: ok what the stopped transaction put down is gone"
pkg update --repo $R/changed-index 2>&1 | while read -r line; do case "$line" in *'index: it is not the file its signature names (PayloadMismatch): refused') echo "pkg-test: ok refused an index changed under its signature";; esac; done
pkg newer | while read -r line; do case "$line" in *'(index 3)') echo "pkg-test: ok the changed index left index 3 accepted";; esac; done
pkg list | while read -r line; do case "$line" in 'pkg-lib '*'[dependency]') echo "pkg-test: ok listed pkg-lib as a dependency";; 'pkg-user '*'[dependency]') echo "pkg-test: pkg-user listed as a dependency";; esac; done
pkg autoremove | while read -r line; do case "$line" in 'pkg: every package installed is asked for, or needed by one that is') echo "pkg-test: ok autoremove kept what pkg-user needs";; esac; done
pkg owns /bin/pkg-lib | while read -r line; do case "$line" in 'pkg-lib 1.0') echo "pkg-test: ok owns named pkg-lib";; esac; done
pkg owns /bin/pkg-nobody || echo "pkg-test: ok owns named no package for a file nobody has"
pkg verify && echo "pkg-test: ok verify found every file as installed"
echo "pkg-base: changed" > /bin/pkg-base
pkg verify 2>&1 | while read -r line; do case "$line" in 'pkg-base: /bin/pkg-base is not the file it was installed as') echo "pkg-test: ok verify named the changed file";; esac; done
pkg verify pkg-lib && echo "pkg-test: ok verify of pkg-lib alone passed"
pkg remove pkg-user pkg-lib 2>&1 | while read -r line; do case "$line" in *'/bin/pkg-user.pkg-old is in the way of /bin/pkg-user being set aside: refused, nothing changed') echo "pkg-test: ok refused a removal with something in the way";; esac; done
read -r line < /bin/pkg-lib && echo "pkg-test: ok the refused removal changed nothing"
pkg install $P/statd.fxpkg > /dev/null
pkg mark statd dependency && echo "pkg-test: ok marked statd a dependency"
pkg autoremove | while read -r line; do case "$line" in 'statd: nothing asked for needs it') echo "pkg-test: ok autoremove named statd";; 'pkg-lib: '*) echo "pkg-test: autoremove named pkg-lib";; esac; done
ferrix-statd --seconds 1 > /dev/null && echo "pkg-test: ok autoremove without --yes changed nothing"
pkg autoremove --yes && echo "pkg-test: ok autoremoved"
ferrix-statd --seconds 1 > /dev/null 2>&1 || echo "pkg-test: ok statd went"
read -r line < /bin/pkg-lib && echo "pkg-test: ok pkg-lib stayed, pkg-user needs it"
pkg list | while read -r line; do case "$line" in 'pkg-base '*) echo "pkg-test: ok pkg-base stayed";; esac; done
pkg install $P/conf1.fxpkg > /dev/null && echo "pkg-test: ok installed pkg-conf"
echo "pkg-conf: mine" > /etc/pkg-conf.conf
pkg install --replace $P/conf2.fxpkg | while read -r line; do case "$line" in "pkg: kept your /etc/pkg-conf.conf; pkg-conf's version is /etc/pkg-conf.conf.pkg-dist") echo "pkg-test: ok kept a changed configuration file";; esac; done
read -r line < /etc/pkg-conf.conf && case "$line" in 'pkg-conf: mine') echo "pkg-test: ok the person's configuration stayed";; esac
read -r line < /etc/pkg-conf.conf.pkg-dist && case "$line" in 'pkg-conf: two') echo "pkg-test: ok the new version is beside it";; esac
pkg verify pkg-conf | while read -r line; do case "$line" in 'pkg-conf: /etc/pkg-conf.conf is changed from the version installed (a configuration file)') echo "pkg-test: ok verify named the configuration as changed";; esac; done
pkg remove pkg-conf | while read -r line; do case "$line" in "pkg: left /etc/pkg-conf.conf in place: it is changed from pkg-conf's") echo "pkg-test: ok the removal left the changed configuration";; esac; done
dhcpc -i eth0 -n -q -t 5 -T 2 > /dev/null && echo "pkg-test: ok took a lease"
pkg install $P/curl.fxpkg > /dev/null && echo "pkg-test: ok installed curl"
W=http://10.0.2.2:@PORT@
pkg update --repo $W/good 2>&1 | while read -r line; do case "$line" in *'(BelowFloor): refused') echo "pkg-test: ok refused an older index over HTTP";; esac; done
pkg update --repo $W/web | while read -r line; do case "$line" in 'pkg: accepted index 5 for '*) echo "pkg-test: ok accepted index 5 over HTTP";; esac; done
pkg upgrade --repo $W/web > /dev/null && echo "pkg-test: ok upgraded over HTTP"
read -r line < /bin/pkg-base && case "$line" in 'pkg-base: web') echo "pkg-test: ok pkg-base 1.2 came over HTTP";; esac
pkg clean | while read -r line; do case "$line" in 'pkg: removed 1 file(s) from /var/cache/pkg') echo "pkg-test: ok the fetched package was kept, and clean emptied the cache";; esac; done
pkg update | while read -r line; do case "$line" in 'pkg: index 5 for '*' is the one accepted already') echo "pkg-test: ok the second mirror answered";; esac; done
pkg search WEBLIB | while read -r line; do case "$line" in "pkg-weblib "*"test-pkg's pkg-weblib") echo "pkg-test: ok search found pkg-weblib by its name";; "pkg-web "*) echo "pkg-test: search named pkg-web for weblib";; esac; done
pkg info pkg-web | while read -r line; do case "$line" in 'not installed: in index 5, pkg install pkg-web fetches it') echo "pkg-test: ok info came from the index";; esac; done
pkg install pkg-web | while read -r line; do case "$line" in 'pkg: installed pkg-weblib 1.0 (1 files)') echo "pkg-test: ok pkg-weblib came with it";; 'pkg: installed pkg-web 1.0 (1 files)') echo "pkg-test: ok installed pkg-web by name";; esac; done
read -r line < /bin/pkg-web && case "$line" in 'pkg-web: named') echo "pkg-test: ok pkg-web runs";; esac
pkg list | while read -r line; do case "$line" in 'pkg-weblib '*'[dependency]') echo "pkg-test: ok pkg-weblib is a dependency";; 'pkg-web '*'[dependency]') echo "pkg-test: pkg-web listed as a dependency";; esac; done
pkg install pkg-web 2>&1 | while read -r line; do case "$line" in 'pkg: pkg-web 1.0 is installed already; pkg upgrade pkg-web fetches a newer one') echo "pkg-test: ok refused a name installed already";; esac; done
pkg install pkg-web $P/base.fxpkg 2>&1 | while read -r line; do case "$line" in 'pkg: install takes package files or names, not both: run it once for each') echo "pkg-test: ok refused files and names together";; esac; done
pkg rollback | while read -r line; do case "$line" in 'pkg: removed pkg-web 1.0, which the last transaction installed') echo "pkg-test: ok rollback took pkg-web out again";; esac; done
read -r line < /bin/pkg-web || echo "pkg-test: ok pkg-web is gone"
pkg install $P/conf1.fxpkg > /dev/null
pkg install --replace $P/conf2.fxpkg > /dev/null
pkg rollback | while read -r line; do case "$line" in 'pkg: rolled pkg-conf back from 2.0 to 1.0') echo "pkg-test: ok rolled pkg-conf back to 1.0";; esac; done
read -r line < /bin/pkg-conf && case "$line" in 'pkg-conf: 1.0') echo "pkg-test: ok pkg-conf 1.0 is back";; esac
pkg install --replace $P/conf2.fxpkg > /dev/null
while read -r word id; do case "$word" in id) echo "changed" >> /var/lib/pkg/saved-$id/bin/pkg-conf;; esac; done < /var/lib/pkg/last
pkg rollback 2>&1 | while read -r line; do case "$line" in *"/bin/pkg-conf's copy from before the last transaction is not the file it was: refused, nothing changed") echo "pkg-test: ok refused a changed saved file";; esac; done
read -r line < /bin/pkg-conf && case "$line" in 'pkg-conf: 2.0') echo "pkg-test: ok the refused rollback changed nothing";; esac
"#;

/// The lines the boot must print, in any order.
const WANTED: [&str; 97] = [
    "pkg-test: started",
    "pkg-test: ok installed",
    "pkg-test: ok listed",
    "pkg-test: ok info",
    "pkg-test: ok ran",
    "pkg-test: ok removed",
    "pkg-test: ok gone",
    "pkg-test: ok refused a changed file",
    "pkg-test: ok nothing of it went in",
    "pkg-test: ok refused a missing dependency",
    "pkg-test: ok installed together",
    "pkg-test: ok user is there",
    "pkg-test: ok refused an installed package without --replace",
    "pkg-test: ok refused a changed replacement",
    "pkg-test: ok the old version stayed",
    "pkg-test: ok replaced",
    "pkg-test: ok the new version is there",
    "pkg-test: ok its new file is there",
    "pkg-test: ok listed as 2.0",
    "pkg-test: ok what depends on it stayed",
    "pkg-test: ok replaced back",
    "pkg-test: ok the newer version's own file went with it",
    "pkg-test: ok refused removing a dependency",
    "pkg-test: ok removed both",
    "pkg-test: ok installed for the repository",
    "pkg-test: ok newer wants an accepted index",
    "pkg-test: ok accepted index 2",
    "pkg-test: ok newer named the security fix",
    "pkg-test: ok newer gave its advisory",
    "pkg-test: ok newer named pkg-user 2.0",
    "pkg-test: ok refused an older index",
    "pkg-test: ok refused another index 2",
    "pkg-test: ok refused a wrong digest",
    "pkg-test: ok refused an index signed by another key",
    "pkg-test: ok refused an unsigned index",
    "pkg-test: ok refused another package's signature",
    "pkg-test: ok refused an unsigned package",
    "pkg-test: ok the refused upgrade changed nothing",
    "pkg-test: ok nothing it needed went in",
    "pkg-test: ok upgraded",
    "pkg-test: ok the security fix is in",
    "pkg-test: ok pkg-user is 2.0",
    "pkg-test: ok what it needs came with it",
    "pkg-test: ok up to date",
    "pkg-test: ok accepted index 3",
    "pkg-test: ok refused a dependency nobody has",
    "pkg-test: ok pkg-user stayed 2.0",
    "pkg-test: ok refused a replacement with something in the way",
    "pkg-test: ok the refused replacement changed nothing",
    "pkg-test: ok pkg undid a stopped transaction",
    "pkg-test: ok what the stopped transaction put down is gone",
    "pkg-test: ok refused an index changed under its signature",
    "pkg-test: ok the changed index left index 3 accepted",
    "pkg-test: ok listed pkg-lib as a dependency",
    "pkg-test: ok autoremove kept what pkg-user needs",
    "pkg-test: ok owns named pkg-lib",
    "pkg-test: ok owns named no package for a file nobody has",
    "pkg-test: ok verify found every file as installed",
    "pkg-test: ok verify named the changed file",
    "pkg-test: ok verify of pkg-lib alone passed",
    "pkg-test: ok refused a removal with something in the way",
    "pkg-test: ok the refused removal changed nothing",
    "pkg-test: ok marked statd a dependency",
    "pkg-test: ok autoremove named statd",
    "pkg-test: ok autoremove without --yes changed nothing",
    "pkg-test: ok autoremoved",
    "pkg-test: ok statd went",
    "pkg-test: ok pkg-lib stayed, pkg-user needs it",
    "pkg-test: ok pkg-base stayed",
    "pkg-test: ok installed pkg-conf",
    "pkg-test: ok kept a changed configuration file",
    "pkg-test: ok the person's configuration stayed",
    "pkg-test: ok the new version is beside it",
    "pkg-test: ok verify named the configuration as changed",
    "pkg-test: ok the removal left the changed configuration",
    "pkg-test: ok search found pkg-weblib by its name",
    "pkg-test: ok info came from the index",
    "pkg-test: ok pkg-weblib came with it",
    "pkg-test: ok installed pkg-web by name",
    "pkg-test: ok pkg-web runs",
    "pkg-test: ok pkg-weblib is a dependency",
    "pkg-test: ok refused a name installed already",
    "pkg-test: ok refused files and names together",
    "pkg-test: ok took a lease",
    "pkg-test: ok installed curl",
    "pkg-test: ok refused an older index over HTTP",
    "pkg-test: ok accepted index 5 over HTTP",
    "pkg-test: ok upgraded over HTTP",
    "pkg-test: ok pkg-base 1.2 came over HTTP",
    "pkg-test: ok the fetched package was kept, and clean emptied the cache",
    "pkg-test: ok the second mirror answered",
    "pkg-test: ok rollback took pkg-web out again",
    "pkg-test: ok pkg-web is gone",
    "pkg-test: ok rolled pkg-conf back to 1.0",
    "pkg-test: ok pkg-conf 1.0 is back",
    "pkg-test: ok refused a changed saved file",
    "pkg-test: ok the refused rollback changed nothing",
];

/// The lines the boot must not print.
const UNWANTED: [&str; 5] = [
    "pkg-test: still listed",
    "pkg-test: pkg-user listed as a dependency",
    "pkg-test: autoremove named pkg-lib",
    "pkg-test: search named pkg-web for weblib",
    "pkg-test: pkg-web listed as a dependency",
];

/// Serve the repositories among `files`, those under [`REPOSITORIES`],
/// over HTTP on the host's loopback, which the guest reaches at
/// `10.0.2.2`; returns the port. They are written under the
/// architecture's build directory first, and served from there by a thread
/// that lasts as long as xtask does.
///
/// # Errors
///
/// A file that cannot be written, or no port to listen on.
fn serve(arch: Arch, files: &[File]) -> Result<u16> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let dir = paths::build_dir(arch).join("pkg-web");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|error| Error::new(format!("{}: {error}", dir.display())))?;
    }
    let prefix = format!("{REPOSITORIES}/");
    for file in files {
        let (Some(at), Content::Bytes(bytes)) = (file.path.strip_prefix(&prefix), &file.content)
        else {
            continue;
        };
        let path = dir.join(at);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::new(format!("{}: {error}", parent.display())))?;
        }
        std::fs::write(&path, bytes)
            .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
    }
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .map_err(|error| Error::new(format!("no port on the loopback for test-pkg: {error}")))?;
    let port = listener.local_addr()?.port();
    let _server = std::thread::Builder::new()
        .name("ferrix-pkg-web".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Ok(clone) = stream.try_clone() else { continue };
                let mut reader = BufReader::new(clone);
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                    line.clear();
                }
                // Only a plain path beneath the directory is served.
                let asked = first.split(' ').nth(1).unwrap_or("/");
                let safe = !asked.split('/').any(|part| part == "..");
                let body = safe
                    .then(|| std::fs::read(dir.join(asked.trim_start_matches('/'))).ok())
                    .flatten();
                let _ = match body {
                    Some(bytes) => stream
                        .write_all(
                            format!(
                                "HTTP/1.0 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                bytes.len()
                            )
                            .as_bytes(),
                        )
                        .and_then(|()| stream.write_all(&bytes)),
                    None => stream.write_all(
                        b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ),
                };
            }
        })
        .map_err(|error| Error::new(format!("test-pkg's web server: {error}")))?;
    println!(
        "  {arch}: serving test-pkg's repositories over HTTP on port {port}, 10.0.2.2 to the guest"
    );
    Ok(port)
}

/// What `repo-check` must say of each of the boot's repositories
/// ([`repositories`]): `None` that it passes, else a word of its refusal.
const HOST_CHECKS: [(&str, Option<&str>); 9] = [
    ("good", None),
    ("older", None),
    ("same-sequence", None),
    ("missing", None),
    ("web", None),
    ("bad-digest", Some("its SHA-256 differs")),
    ("bad-signature", Some("(BadSignature)")),
    ("unsigned", Some("there is no index.toml.fxsig")),
    ("changed-index", Some("(PayloadMismatch)")),
];

/// `repo-check`'s reading of the boot's repositories on the host, under the
/// throwaway key (`crate::repo::check_files`): each of [`HOST_CHECKS`]
/// passes or is refused as it says, as the boot's `pkg` must find them, so
/// the check a published repository goes through is held to the same
/// cases.
fn checked_on_the_host(arch: Arch, files: &[File], signer: &Signer) -> Result<()> {
    let anchors = crate::repo::anchors_of(&signer.anchors())?;
    for (dir, refusal) in HOST_CHECKS {
        let at = format!("{REPOSITORIES}/{dir}/{}/", arch.name());
        let mut found = std::collections::BTreeMap::new();
        for file in files {
            if let (Some(name), Content::Bytes(bytes)) =
                (file.path.strip_prefix(&at), &file.content)
            {
                let _ = found.insert(name.to_owned(), bytes.clone());
            }
        }
        let checked = crate::repo::check_files(arch, &found, &anchors);
        match (refusal, checked) {
            (None, Ok(_)) => {}
            (Some(word), Err(error)) if error.to_string().contains(word) => {}
            (None, Err(error)) => {
                return Err(Error::new(format!(
                    "{arch}: repo-check refused test-pkg's {dir} repository: {error}"
                )));
            }
            (Some(word), checked) => {
                return Err(Error::new(format!(
                    "{arch}: repo-check did not refuse test-pkg's {dir} repository for `{word}`: \
                     {:?}",
                    checked.map(|index| index.sequence)
                )));
            }
        }
    }
    println!("  {arch}: repo-check passed five of test-pkg's repositories and refused four");
    Ok(())
}

/// `test-pkg`'s packages under [`PACKAGES`], with `pkg` itself at
/// [`PROGRAM`]: statd, pkg-base 1.0 and 2.0 with a copy of each changed
/// after its record was written, pkg-user, and pkg-conf 1.0 and 2.0.
fn local_files(arch: Arch, program: &[u8], statd: Vec<u8>) -> Result<Vec<File>> {
    let base = made("pkg-base", &[], arch)?;
    let changed = initramfs::with_files_changed(&base, |name, data| {
        Ok((name == "bin/pkg-base").then(|| [data, b"changed\n".as_slice()].concat()))
    })?;
    // pkg-base 2.0: its line changed and a file of its own added, and
    // a copy of it with one byte changed after its record was written.
    let base2 = made_at("pkg-base", "2.0", "two", Some("pkg-base-two"), &[], arch)?;
    let changed2 = initramfs::with_files_changed(&base2, |name, data| {
        Ok((name == "bin/pkg-base").then(|| [data, b"changed\n".as_slice()].concat()))
    })?;
    Ok(vec![
        File {
            path: PROGRAM.to_owned(),
            mode: 0o755,
            content: Content::Bytes(program.to_vec()),
        },
        package_file("statd", statd),
        package_file("base", base),
        package_file("changed", changed),
        package_file("user", made("pkg-user", &["pkg-base"], arch)?),
        package_file("base2", base2),
        package_file("changed2", changed2),
        package_file("conf1", made_config("1.0", "one", arch)?),
        package_file("conf2", made_config("2.0", "two", arch)?),
    ])
}

/// `name`'s package as a file under [`PACKAGES`].
fn package_file(name: &str, bytes: Vec<u8>) -> File {
    File {
        path: format!("{PACKAGES}/{name}.fxpkg"),
        mode: 0o644,
        content: Content::Bytes(bytes),
    }
}

/// Seconds `test-pkg` waits for its shell to exit, when `--timeout` is not
/// given: the boot and the whole script. Under TCG on a loaded host an
/// aarch64 boot alone reached the script at 119.7 s (2026-12-25, load 35),
/// so test-boot's 120 s cut the script off after three lines.
const TIMEOUT: u64 = 300;

/// `cargo xtask test-pkg`: on each architecture, `pkg` installs, runs and
/// removes the stat service, and refuses what it must.
///
/// # Errors
///
/// A build that fails, or a line the boot did not print.
pub(crate) fn test_pkg(args: &Args) -> Result<()> {
    if !carries_it()? {
        return Err(Error::new(
            "test-pkg boots the package manager, and this run's profile has packages = \"absent\" \
             (the default, present, and max do): run it with --kernel-profile fast, or desktop \
             on ARMv7-A, which fast is not built for",
        ));
    }
    let mut signer = Signer::new()?;
    // The repositories are fetched over HTTP too: the guest takes a lease
    // and reaches the host at 10.0.2.2 (`serve`).
    let args = &Args {
        net: true,
        timeout: if args.timeout_given {
            args.timeout
        } else {
            TIMEOUT
        },
        ..args.clone()
    };
    for arch in args.arches()? {
        let Some(program) = build_trusting(arch, Some(&signer.anchors()), "pkg-test-anchors")?
        else {
            continue;
        };
        let statd = crate::apps::built_package("statd", arch, args.release)?
            .ok_or_else(|| Error::new(format!("the statd app is not built for {arch}")))?;
        let mut files = local_files(arch, &read(&program)?, read(&statd)?)?;
        files.extend(repositories(arch, &mut signer)?);
        checked_on_the_host(arch, &files, &signer)?;
        // The same repositories, served by the host over HTTP, and curl, which
        // pkg fetches with, installed by pkg itself from its package.
        let port = serve(arch, &files)?;
        let curl = crate::apps::built_package("curl", arch, args.release)?.ok_or_else(|| {
            Error::new(format!(
                "the curl app is not built for {arch}, and test-pkg fetches over HTTP with it"
            ))
        })?;
        files.push(package_file("curl", read(&curl)?));
        files.extend(crate::dhcp::carried(arch)?);
        // Two mirrors: the first answers nothing (the discard port, which
        // nothing on the loopback serves), the second is the host's.
        files.push(File {
            path: "etc/pkg/repository".to_owned(),
            mode: 0o644,
            content: Content::Bytes(
                format!(
                    "# test-pkg's mirrors\nhttp://10.0.2.2:9/none\nhttp://10.0.2.2:{port}/web\n"
                )
                .into_bytes(),
            ),
        });
        let shell_program = zinc::built(arch)?.ok_or_else(|| {
            Error::new(format!(
                "zinc is not built for {arch}, and test-pkg runs its checks in it"
            ))
        })?;
        let script = format!(
            "{}exit {}\n",
            SCRIPT.replace("@PORT@", &port.to_string()),
            shell::STATUS
        );
        let loader = cargo::build_loader(arch, args.release)?;
        let kernel = cargo::build_kernel_with_init(arch, args.release, &shell_program, &script)?;
        let natives = native::build(arch, args.release)?;
        let initramfs = initramfs::build(None, &natives, None, &files)?;
        // On ARMv7-A, with `ferrix.unisolated`: devmgr starts no driver
        // there without it, the network's included, and the HTTP row needs
        // the network (`crate::ARMV7A_DEVELOPMENT_WORD`).
        let cmdline = crate::arch_cmdline(arch, args);
        let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, cmdline.as_deref())?;
        let lines = qemu::watch_then(arch, &image, &kernel, args, shell::EXITED, |_| Ok(()))?;
        let printed = |want: &str| lines.iter().any(|line| line.trim_end().ends_with(want));
        let missing: Vec<&str> = WANTED.into_iter().filter(|want| !printed(want)).collect();
        let unwanted: Vec<&str> = UNWANTED.into_iter().filter(|line| printed(line)).collect();
        if !missing.is_empty() || !unwanted.is_empty() {
            let tail: Vec<&str> = lines
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(String::as_str)
                .collect();
            return Err(Error::new(format!(
                "{arch}: test-pkg is missing [{}] and printed [{}]\n  The boot's last lines:\n    {}",
                missing.join(", "),
                unwanted.join(", "),
                tail.join("\n    ")
            )));
        }
        services(arch, args, &read(&program)?)?;
        println!(
            "{arch}: pkg installed, ran and removed the stat service, replaced a package and back, \
             upgraded from a signed repository with its security fix, refused all sixteen, undid a \
             stopped transaction, removed and checked what it installed, kept a changed \
             configuration file, upgraded over HTTP with curl from the second of two mirrors, \
             found, read and installed a package there by name with what it needs, and \
             restarted, left stopped and stopped a packaged service under init"
        );
    }
    Ok(())
}

/// `pkg-svc` of `version`: a program that writes `says` and its pid to
/// `/run/pkg-svc.says` and then waits, and `pkg-svc.service`, which runs it
/// (`docs/PACKAGES.md` §3.4).
fn made_service(version: &str, says: &str, arch: Arch) -> Result<Vec<u8>> {
    let text = format!(
        "[package]\nname = \"pkg-svc\"\nversion = \"{version}\"\ndescription = \"test-pkg's pkg-svc\"\n\
         license = \"MIT\"\nabi = \"linux\"\narches = [\"{arch}\"]\n\n\
         [[package.files]]\nfrom = \"pkg-svc\"\nto = \"bin/pkg-svc\"\nmode = \"755\"\n\n\
         [[package.files]]\nfrom = \"pkg-svc.service\"\nto = \"{UNIT}\"\nmode = \"644\"\n",
        arch = arch.name()
    );
    let mut package = manifest::recipe(&text)
        .map_err(|error| Error::new(format!("test-pkg's pkg-svc: {error}")))?
        .package;
    package.arches = vec![arch.name().to_owned()];
    let program = format!("echo \"{says} $$\" > /run/pkg-svc.says\nexec /bin/busybox sleep 1000\n")
        .into_bytes();
    let unit = b"[Unit]\nDescription=test-pkg's packaged service\n\n[Service]\n\
                 ExecStart=/bin/busybox sh /bin/pkg-svc\n"
        .to_vec();
    let record = Record {
        package,
        files: vec![
            Installed::of("bin/pkg-svc", 0o755, &program),
            Installed::of(UNIT, 0o644, &unit),
        ],
    };
    initramfs::package(&[
        File {
            path: "bin/pkg-svc".to_owned(),
            mode: 0o755,
            content: Content::Bytes(program),
        },
        File {
            path: UNIT.to_owned(),
            mode: 0o644,
            content: Content::Bytes(unit),
        },
        File {
            path: record::path("pkg-svc"),
            mode: 0o644,
            content: Content::Bytes(record::render(&record).into_bytes()),
        },
    ])
}

/// Where `pkg-svc`'s unit goes: the image's unit directory, which `pkg`
/// asks init to read again when a package puts a unit there.
const UNIT: &str = "lib/ferrix/units/pkg-svc.service";

/// The service stage's walk: a unit of init's, as `test-devloop`'s is,
/// since only with init as pid 1 is there a service to restart. Each check
/// is waited for a few times, since `svc start` returns when the program
/// is started, not when it has written its line.
const SERVICE_SCRIPT: &str = r#"export PATH=/bin:/sbin:/usr/bin
say() { echo "pkg-svc-test: $*"; }
P=/var/lib/pkg-test
says() {
    for try in 1 2 3 4 5 6 7 8 9 10; do
        read -r word pid < /run/pkg-svc.says 2>/dev/null && [ "$word" = "$1" ] && return 0
        sleep 1
    done
    return 1
}
main_pid() { svc status pkg-svc.service | sed -n 's/^ *Main PID: *//p'; }
active() { svc status pkg-svc.service | sed -n 's/^ *Active: *\([a-z]*\).*/\1/p'; }
say "started"
pkg install $P/svc1.fxpkg > /dev/null && say "ok installed pkg-svc"
svc start pkg-svc.service > /dev/null && says one && say "ok pkg-svc 1.0 runs"
before=$(main_pid)
pkg install --replace $P/svc2.fxpkg > /dev/null && say "ok replaced pkg-svc"
says two && say "ok the upgrade restarted pkg-svc into 2.0"
after=$(main_pid)
[ -n "$before" ] && [ -n "$after" ] && [ "$before" != "$after" ] && say "ok its main pid changed"
kill -0 "$before" 2>/dev/null || say "ok the old process is gone"
svc stop pkg-svc.service > /dev/null
pkg install --replace $P/svc1.fxpkg > /dev/null && say "ok replaced it back while stopped"
sleep 2
[ "$(active)" = inactive ] && says two && say "ok a stopped service stayed stopped"
svc start pkg-svc.service > /dev/null && says one && say "ok pkg-svc 1.0 runs again"
pid=$(main_pid)
pkg remove pkg-svc > /dev/null && say "ok removed pkg-svc"
sleep 1
kill -0 "$pid" 2>/dev/null || say "ok the removal stopped it"
say "done"
svc poweroff
"#;

/// The lines the service stage must print.
const SERVICE_WANTED: [&str; 12] = [
    "pkg-svc-test: started",
    "pkg-svc-test: ok installed pkg-svc",
    "pkg-svc-test: ok pkg-svc 1.0 runs",
    "pkg-svc-test: ok replaced pkg-svc",
    "pkg-svc-test: ok the upgrade restarted pkg-svc into 2.0",
    "pkg-svc-test: ok its main pid changed",
    "pkg-svc-test: ok the old process is gone",
    "pkg-svc-test: ok replaced it back while stopped",
    "pkg-svc-test: ok a stopped service stayed stopped",
    "pkg-svc-test: ok pkg-svc 1.0 runs again",
    "pkg-svc-test: ok removed pkg-svc",
    "pkg-svc-test: ok the removal stopped it",
];

/// The service stage's own unit, on the console where the host reads it.
const SERVICE_UNIT: &str = "[Unit]\nDescription=test-pkg's service stage\n\n[Service]\n\
     ExecStart=/bin/busybox sh /etc/ferrix/pkg-svc-test.sh\n\
     StandardOutput=console\nStandardError=console\n";

/// `test-pkg`'s second boot of `arch`, with init as pid 1 and `program` as
/// `/bin/pkg`: an upgrade restarts the packaged service it replaced, a
/// service stopped stays stopped across one, and a removal stops it
/// (`docs/PACKAGES.md` §3.4).
fn services(arch: Arch, args: &Args, program: &[u8]) -> Result<()> {
    let mut files = crate::init::carried(arch)?;
    if files.is_empty() {
        return Err(Error::new(format!(
            "init is not built for {arch}, and test-pkg's service stage runs under it"
        )));
    }
    let text = |path: &str, text: &str| File {
        path: path.to_owned(),
        mode: 0o644,
        content: Content::Bytes(text.as_bytes().to_vec()),
    };
    let link = |path: &str, to: &str| File {
        path: path.to_owned(),
        mode: 0o777,
        content: Content::Link(to.to_owned()),
    };
    files.extend([
        File {
            path: PROGRAM.to_owned(),
            mode: 0o755,
            content: Content::Bytes(program.to_vec()),
        },
        package_file("svc1", made_service("1.0", "one", arch)?),
        package_file("svc2", made_service("2.0", "two", arch)?),
        text("etc/ferrix/units/pkg-svc-test.service", SERVICE_UNIT),
        link(
            "etc/ferrix/units/multi-user.target.wants/pkg-svc-test.service",
            "/etc/ferrix/units/pkg-svc-test.service",
        ),
        text("etc/ferrix/pkg-svc-test.sh", SERVICE_SCRIPT),
        // No shell on the console: its prompt would be drawn into the lines.
        link("etc/ferrix/units/getty@.service", "/dev/null"),
    ]);
    let shell =
        zinc::built(arch)?.ok_or_else(|| Error::new(format!("zinc is not built for {arch}")))?;
    let busybox = crate::busybox::program(arch)?;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel(arch, args.release)?;
    let natives = native::build(arch, args.release)?;
    let archive = initramfs::build(Some(&busybox), &natives, Some(&read(&shell)?), &files)?;
    let options = crate::init::command_line_of(arch);
    let image = fat::write_image_with(arch, &loader, &kernel, &archive, Some(&options))?;
    println!("  {arch}: the service stage: pkg-svc upgraded, stopped and removed under init");
    let lines = qemu::watch_to_power_off(arch, &image, &kernel, args, qemu::SUCCESS_MARKER)?;
    let printed = |want: &str| lines.iter().any(|line| line.trim_end().ends_with(want));
    let missing: Vec<&str> = SERVICE_WANTED
        .into_iter()
        .filter(|want| !printed(want))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let tail: Vec<&str> = lines
        .iter()
        .rev()
        .take(40)
        .rev()
        .map(String::as_str)
        .collect();
    Err(Error::new(format!(
        "{arch}: test-pkg's service stage is missing [{}]\n  The boot's last lines:\n    {}",
        missing.join(", "),
        tail.join("\n    ")
    )))
}

/// `test-pkg`, or `install-app`: the package manager's two commands.
///
/// # Errors
///
/// As [`test_pkg`] and [`install_app`].
pub(crate) fn run(command: &str, args: &Args) -> Result<()> {
    if command == "install-app" {
        install_app(args)
    } else {
        test_pkg(args)
    }
}

/// `cargo xtask install-app --app NAME [--to DIR]`: build each app named
/// for this machine and put it in the running system, each in the place of
/// the version installed (`docs/DEV-ON-FERRIX.md` §4.4, D5): what a developer
/// on Ferrix types between an edit and running the result.
///
/// It is `build-apps` and then `pkg install --replace`, with the `pkg` this
/// tree builds, so that the tree being worked on decides what a replacement
/// is. On Ferrix the root is `/`, and writing it is root's, as `pkg`'s is;
/// anywhere else the root has to be named with `--to`, since `/` there is
/// not a Ferrix system and an app's files have no business in it.
///
/// # Errors
///
/// No `--app`, a root that is not named off Ferrix, a build that fails, or a
/// refusal of `pkg`'s, which it prints.
pub(crate) fn install_app(args: &Args) -> Result<()> {
    if args.apps.is_empty() {
        return Err(Error::new("install-app needs the app: --app NAME"));
    }
    let arch = Arch::host();
    let root = install_root(args.to.as_deref(), on_ferrix())?;
    let program = build(arch)?.ok_or_else(|| Error::new(format!("pkg is not built for {arch}")))?;
    let mut packages = Vec::new();
    for name in &args.apps {
        let package = crate::apps::built_package(name, arch, args.release)?
            .ok_or_else(|| Error::new(format!("the app {name} is not built for {arch}")))?;
        packages.push(package);
    }
    let status = std::process::Command::new(&program)
        .args(pkg_arguments(&root, &packages))
        .status()
        .map_err(|error| Error::new(format!("running {}: {error}", program.display())))?;
    if !status.success() {
        return Err(Error::new(format!(
            "pkg did not replace {}: it said why above{}",
            args.apps.join(", "),
            if on_ferrix() && root == "/" {
                " (writing / is root's: `su -c 'cargo xtask install-app ...'`)"
            } else {
                ""
            }
        )));
    }
    Ok(())
}

/// The root [`install_app`] writes: `--to`'s, or `/` on Ferrix alone.
fn install_root(to: Option<&str>, on_ferrix: bool) -> Result<String> {
    match to {
        Some(dir) => Ok(dir.to_owned()),
        None if on_ferrix => Ok("/".to_owned()),
        None => Err(Error::new(
            "install-app puts an app into a running Ferrix; on another system name the root to \
             install into with --to DIR",
        )),
    }
}

/// `pkg`'s command line for [`install_app`].
fn pkg_arguments(root: &str, packages: &[PathBuf]) -> Vec<std::ffi::OsString> {
    let mut arguments: Vec<std::ffi::OsString> = vec![
        "--root".into(),
        root.into(),
        "install".into(),
        "--replace".into(),
    ];
    arguments.extend(packages.iter().map(|path| path.as_os_str().to_owned()));
    arguments
}

/// Whether this process runs on Ferrix, whose `uname -s` says so.
fn on_ferrix() -> bool {
    std::process::Command::new("uname")
        .arg("-s")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "Ferrix")
}

#[cfg(test)]
mod tests {
    use super::{
        SCRIPT, SERVICE_SCRIPT, SERVICE_WANTED, WANTED, image_anchors_for, install_root,
        pkg_arguments,
    };

    #[test]
    fn every_line_the_service_stage_wants_is_one_its_script_says() {
        for want in SERVICE_WANTED {
            let said = want.trim_start_matches("pkg-svc-test: ");
            assert!(
                SERVICE_SCRIPT.contains(&format!("say \"{said}\"")),
                "{want}"
            );
        }
    }

    const ANCHORS: &str = "[development.slot]\nkind = \"slot\"\nanchor_id = 32768\n\
        public_key = \"aa\"\n\n[development.package]\nkind = \"package\"\n\
        anchor_id = 32771\npublic_key = \"bb\"\n\n[release.package]\nkind = \"package\"\n\
        anchor_id = 0\npublic_key = \"cc\"\n";

    #[test]
    fn a_development_image_trusts_the_development_package_key_alone() {
        // Level none: the development package anchor, and neither the slot
        // key nor any release one.
        assert_eq!(
            image_anchors_for("none", ANCHORS).unwrap().as_deref(),
            Some("0x8003:bb")
        );
        // Any claimed level, or one that did not resolve: nothing.
        for level in ["present", "dal-c", "eal5"] {
            assert_eq!(image_anchors_for(level, ANCHORS).unwrap(), None, "{level}");
        }
        // No package key in a file: nothing either.
        let without =
            "[development.slot]\nkind = \"slot\"\nanchor_id = 32768\npublic_key = \"aa\"\n";
        assert_eq!(image_anchors_for("none", without).unwrap(), None);
        // The real file reads.
        let real =
            std::fs::read_to_string(crate::paths::workspace_root().join(super::ANCHORS_FILE))
                .unwrap();
        let given = image_anchors_for("none", &real).unwrap().unwrap();
        assert!(
            given.starts_with("0x8003:"),
            "a development image's pkg trusts the development package key 0x8003: {given}"
        );
    }

    #[test]
    fn install_app_writes_slash_on_ferrix_alone() {
        assert_eq!(install_root(None, true).unwrap(), "/");
        assert!(install_root(None, false).is_err());
        assert_eq!(install_root(Some("/tmp/r"), false).unwrap(), "/tmp/r");
    }

    #[test]
    fn install_app_asks_pkg_to_replace() {
        let arguments = pkg_arguments("/", &[std::path::PathBuf::from("/b/x.fxpkg")]);
        let words: Vec<&str> = arguments.iter().filter_map(|a| a.to_str()).collect();
        assert_eq!(words, ["--root", "/", "install", "--replace", "/b/x.fxpkg"]);
    }

    #[test]
    fn every_wanted_line_is_one_the_script_echoes() {
        for want in WANTED {
            assert!(SCRIPT.contains(&format!("\"{want}\"")), "{want}");
        }
    }
}
