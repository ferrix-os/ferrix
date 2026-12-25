//! `repo-build` and `repo-check`: the published package repository
//! (`docs/PACKAGES.md` §3.3, `docs/UPDATES.md` §2.4).
//!
//! A repository is a directory per architecture: `index.toml`, the package
//! files it names, and `<file>.fxsig` beside each, the manifest `pkg`
//! verifies (`src/user/system/linux/pkg/src/sig.rs`).
//!
//! **Building.** `repo-build --arch A|all --out DIR` builds every app for
//! each architecture (or the `--app`s named) and adds each package to
//! `DIR/<arch>/`. `DIR` is the repository as it was last published -- a
//! checkout of it, or nothing yet -- so the new index is one above the old
//! one's sequence, keeps the old index's entries, and adds what is new. A
//! version published once is not published again with other bytes: that
//! is refused, and the app needs a new version. The soft signer signs each
//! new package and the index with the development key `--key LABEL`
//! (`dev-package` unless given), in its own key directory, and the key must
//! be one `tools/common/data/signing-anchors.toml` gives a development
//! image's `pkg`: a repository no `pkg` would accept is refused before it is
//! written, not published.
//!
//! **Checking.** `repo-check --from DIR` reads a repository back as `pkg`
//! would, for every architecture in it, under the anchors of
//! `signing-anchors.toml`: the index's signature with its sequence as its
//! security version, then every file it names -- its size, its SHA-256 and
//! its signature as that package's. A file in the directory that no entry
//! names is refused too, since nothing would ever check it.
//!
//! The signing is the soft signer's alone, so neither command is for a
//! release: decision 1 of 2026-12-24, development images only.

use std::collections::BTreeMap;
use std::path::Path;

use ferrix_pkg::index::{self, Entry, Index};
use ferrix_pkg::record::Record;
use ferrix_sigverify::{Anchor, Expect, Kind, verify};

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, cargo};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "repo-build",
        help_at: 264,
        help: &[
            "repo-build    Build every app (or each --app) for --arch A|all and add its package to the repository",
            "              at --out DIR, signed with the development package key --key LABEL (dev-package):",
            "              the index one above DIR's last, versions already published kept (docs/PACKAGES.md §3.3)",
        ],
        run,
    },
    Task {
        name: "repo-check",
        help_at: 265,
        help: &[
            "repo-check    Read the repository at --from DIR back as pkg would: every architecture's index and",
            "              its signature, and every package it names, its size, digest and signature",
        ],
        run,
    },
];

/// The soft signer's label for the development package key unless `--key`
/// names another.
const KEY: &str = "dev-package";

/// What signs a repository's files: the soft signer here, `test-pkg`'s
/// throwaway keys there, a stand-in in the unit tests.
pub(crate) trait Sign {
    /// The manifest of `payload` as `subject`'s, of `security_version`,
    /// for `arch`.
    ///
    /// # Errors
    ///
    /// The signer's refusal.
    fn sign(
        &mut self,
        subject: &str,
        security_version: u32,
        arch: Arch,
        payload: &[u8],
    ) -> Result<Vec<u8>>;
}

/// A manifest's architecture byte and generic hardware family for `arch`
/// (`docs/SIGNING.md` §1.2, §1.4), as `pkg` expects them.
pub(crate) fn manifest_arch(arch: Arch) -> (u8, u32) {
    match arch {
        Arch::X86_64 => (1, 0x0101),
        Arch::AArch64 => (2, 0x0201),
        Arch::Armv7a => (3, 0x0301),
        Arch::Riscv64 => (4, 0x0401),
    }
}

/// Files of an architecture's directory: each a name there and its bytes.
pub(crate) type Files = Vec<(String, Vec<u8>)>;

/// `arch`'s repository after adding `packages` to `previous`, the index
/// last published (`None` for a first): the new index and the files to
/// write beside the old ones, each a name in the architecture's directory
/// and its bytes. A package already published with the same bytes is left
/// as it is.
///
/// # Errors
///
/// A version published already with other bytes, a package for another
/// architecture, two packages of one version, or the signer's refusal.
pub(crate) fn assemble(
    arch: Arch,
    previous: Option<&Index>,
    packages: &[(Record, Vec<u8>)],
    signer: &mut dyn Sign,
) -> Result<(Index, Files)> {
    if let Some(old) = previous.filter(|old| old.arch != arch.name()) {
        return Err(Error::new(format!(
            "the repository's {} directory holds an index for {}",
            arch.name(),
            old.arch
        )));
    }
    let mut entries: Vec<Entry> = previous.map(|old| old.entries.clone()).unwrap_or_default();
    let mut files = Vec::new();
    for (record, bytes) in packages {
        let package = &record.package;
        if !package.arches.iter().any(|name| name == arch.name()) {
            return Err(Error::new(format!(
                "{} {} is not built for {arch}",
                package.name,
                package.version.as_str()
            )));
        }
        let mut entry = index::entry_of(record, bytes);
        entry.file = format!(
            "{}-{}-{}{}",
            entry.name,
            entry.version,
            arch.name(),
            index::PACKAGE_SUFFIX
        );
        if let Some(published) = entries
            .iter()
            .find(|old| old.name == entry.name && old.version == entry.version)
        {
            if published.sha256 == entry.sha256 {
                continue;
            }
            return Err(Error::new(format!(
                "{} {} is published already, and this build of it is other bytes: give it a new \
                 version",
                entry.name, entry.version
            )));
        }
        let block = signer.sign(&entry.name, 0, arch, bytes)?;
        files.push((format!("{}{}", entry.file, SIGNATURE), block));
        files.push((entry.file.clone(), bytes.clone()));
        entries.push(entry);
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.version.cmp(&b.version)));
    let index = Index {
        arch: arch.name().to_owned(),
        sequence: previous.map_or(1, |old| old.sequence + 1),
        entries,
    };
    let text = index::render(&index).into_bytes();
    let sequence = u32::try_from(index.sequence)
        .map_err(|_| Error::new(format!("index sequence {} is past u32", index.sequence)))?;
    let block = signer.sign(INDEX_SUBJECT, sequence, arch, &text)?;
    files.push((format!("{INDEX}{SIGNATURE}"), block));
    files.push((INDEX.to_owned(), text));
    Ok((index, files))
}

/// The index's file name in an architecture's directory.
const INDEX: &str = "index.toml";
/// What a signature's file name adds to its file's.
const SIGNATURE: &str = ".fxsig";
/// The index's subject, which no package can be named.
const INDEX_SUBJECT: &str = ":index";
/// The profile byte of a development build: the only one a package key
/// signs for.
const DEVELOPMENT: u8 = 0xFF;

/// A manifest's subject field for `text`, NUL padded.
fn subject(text: &str) -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    if text.len() > out.len() {
        return Err(Error::new(format!("{text}: a subject past 32 bytes")));
    }
    for (o, b) in out.iter_mut().zip(text.bytes()) {
        *o = b;
    }
    Ok(out)
}

/// Verify `block` as the signature of `what`'s `payload` for `arch` under
/// `anchors`, and return its security version.
fn verified(
    block: &[u8],
    what: &str,
    arch: Arch,
    payload: &[u8],
    anchors: &[Anchor],
) -> Result<u32> {
    let named = subject(what)?;
    let (arch_byte, family) = manifest_arch(arch);
    let families = [family];
    let expect = Expect {
        kind: Kind::Package,
        target: None,
        profile: DEVELOPMENT,
        arch: arch_byte,
        families: &families,
        subject: Some(&named),
        floor: 0,
    };
    let refused = |refusal| Error::new(format!("{what}: its signature is refused ({refusal:?})"));
    let manifest = verify(block, &expect, anchors, &[]).map_err(refused)?;
    let len = u64::try_from(payload.len()).unwrap_or(u64::MAX);
    manifest
        .check_payload(len, &index::sha256(payload))
        .map_err(refused)?;
    Ok(manifest.security_version)
}

/// Check `arch`'s directory, `files` by name, as `pkg` would read it under
/// `anchors`: the index and every package it names. Returns the index.
///
/// # Errors
///
/// The first thing `pkg` would refuse, or a file no entry names.
pub(crate) fn check_files(
    arch: Arch,
    files: &BTreeMap<String, Vec<u8>>,
    anchors: &[Anchor],
) -> Result<Index> {
    let get = |name: &str| {
        files
            .get(name)
            .ok_or_else(|| Error::new(format!("{}: there is no {name}", arch.name())))
    };
    let text = get(INDEX)?;
    let index = std::str::from_utf8(text)
        .map_err(|_| Error::new(format!("{}: {INDEX} is not text", arch.name())))
        .and_then(|text| {
            index::parse(text)
                .map_err(|error| Error::new(format!("{}: {INDEX}: {error}", arch.name())))
        })?;
    if index.arch != arch.name() {
        return Err(Error::new(format!(
            "{}: its index is for {}",
            arch.name(),
            index.arch
        )));
    }
    let version = verified(
        get(&format!("{INDEX}{SIGNATURE}"))?,
        INDEX_SUBJECT,
        arch,
        text,
        anchors,
    )?;
    if u64::from(version) != index.sequence {
        return Err(Error::new(format!(
            "{}: index {} is signed as sequence {version}",
            arch.name(),
            index.sequence
        )));
    }
    let mut named = vec![INDEX.to_owned(), format!("{INDEX}{SIGNATURE}")];
    for entry in &index.entries {
        let bytes = get(&entry.file)?;
        let what = format!("{} {}", entry.name, entry.version);
        if u64::try_from(bytes.len()).ok() != Some(entry.size) {
            return Err(Error::new(format!(
                "{what}: {} is {} bytes, and the index says {}",
                entry.file,
                bytes.len(),
                entry.size
            )));
        }
        if index::sha256(bytes) != entry.sha256 {
            return Err(Error::new(format!(
                "{what}: {} is not the file the index names (its SHA-256 differs)",
                entry.file
            )));
        }
        let _ = verified(
            get(&format!("{}{SIGNATURE}", entry.file))?,
            &entry.name,
            arch,
            bytes,
            anchors,
        )
        .map_err(|error| Error::new(format!("{what}: {error}")))?;
        named.push(entry.file.clone());
        named.push(format!("{}{SIGNATURE}", entry.file));
    }
    if let Some(stray) = files.keys().find(|name| !named.contains(name)) {
        return Err(Error::new(format!(
            "{}: {stray} is in the repository and no entry of its index names it",
            arch.name()
        )));
    }
    Ok(index)
}

/// The development package anchors of `signing-anchors.toml`, which a
/// development image's `pkg` is built trusting.
fn anchors() -> Result<Vec<Anchor>> {
    anchors_of(&crate::pkg::development_anchors()?)
}

/// `FERRIX_PKG_ANCHORS`'s form, `<id>:<hex key> ...`, as anchors.
pub(crate) fn anchors_of(text: &str) -> Result<Vec<Anchor>> {
    let mut out = Vec::new();
    for entry in text.split_whitespace() {
        let (id, key) = entry
            .split_once(':')
            .ok_or_else(|| Error::new(format!("`{entry}` is not <id>:<hex key>")))?;
        let id = match id.strip_prefix("0x") {
            Some(hex) => u16::from_str_radix(hex, 16),
            None => id.parse(),
        }
        .map_err(|_| Error::new(format!("`{id}` is not an anchor id")))?;
        let bytes: Vec<u8> = (0..key.len() / 2)
            .map(|n| {
                key.get(2 * n..2 * n + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            })
            .collect::<Option<_>>()
            .ok_or_else(|| Error::new(format!("anchor {id:#x}'s key is not hex")))?;
        let public_key = bytes
            .try_into()
            .map_err(|_| Error::new(format!("anchor {id:#x}'s key is not 52 bytes")))?;
        out.push(Anchor {
            kind: Kind::Package,
            id,
            public_key,
        });
    }
    Ok(out)
}

/// The files of one architecture's directory, by name.
fn read_dir(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in
        std::fs::read_dir(dir).map_err(|error| Error::new(format!("{}: {error}", dir.display())))?
    {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_symlink() {
            return Err(Error::new(format!(
                "{}/{name} is not a file",
                dir.display()
            )));
        }
        let _ = files.insert(name, std::fs::read(entry.path())?);
    }
    Ok(files)
}

/// The soft signer, on a key of the developer's own key directory.
struct SoftSigner {
    label: String,
    anchor: u16,
    dir: std::path::PathBuf,
}

impl SoftSigner {
    /// The soft signer's answer to `args`.
    fn softsign(args: &[&str]) -> Result<String> {
        let out = std::process::Command::new(cargo::cargo())
            .current_dir(paths::workspace_root())
            .args(["run", "-q", "--release", "-p", "ferrix-softsign", "--"])
            .args(args)
            .output()
            .map_err(|error| Error::new(format!("running the soft signer: {error}")))?;
        if !out.status.success() {
            return Err(Error::new(format!(
                "the soft signer refused {args:?}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// The key `label`, if `pkg` trusts it: its anchor is the
    /// `signing-anchors.toml` development package anchor with its public key.
    fn new(label: &str) -> Result<SoftSigner> {
        let public = SoftSigner::softsign(&["pubkey", label])?;
        let anchor = anchors()?
            .into_iter()
            .find(|anchor| index::hex(&anchor.public_key) == public)
            .ok_or_else(|| {
                Error::new(format!(
                    "the key {label} is no development package anchor of signing-anchors.toml: no \
                     pkg would accept a repository it signs"
                ))
            })?;
        let dir = std::env::temp_dir().join(format!("ferrix-repo-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(SoftSigner {
            label: label.to_owned(),
            anchor: anchor.id,
            dir,
        })
    }
}

impl Sign for SoftSigner {
    fn sign(
        &mut self,
        subject: &str,
        security_version: u32,
        arch: Arch,
        payload: &[u8],
    ) -> Result<Vec<u8>> {
        let (arch_byte, family) = manifest_arch(arch);
        let input = self.dir.join("payload");
        let output = self.dir.join("manifest");
        std::fs::write(&input, payload)?;
        let _ = SoftSigner::softsign(&[
            "sign",
            &self.label,
            "--kind",
            "package",
            "--anchor-id",
            &format!("{:#06x}", self.anchor),
            "--profile",
            &DEVELOPMENT.to_string(),
            "--arch",
            &arch_byte.to_string(),
            "--family",
            &format!("{family:#06x}"),
            "--security-version",
            &security_version.to_string(),
            "--subject",
            subject,
            "--label",
            "repo-build",
            "--payload",
            &input.to_string_lossy(),
            "--out",
            &output.to_string_lossy(),
        ])?;
        Ok(std::fs::read(&output)?)
    }
}

impl Drop for SoftSigner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `repo-build`.
fn build(args: &Args) -> Result<()> {
    let out = args
        .approve
        .out
        .as_deref()
        .ok_or_else(|| Error::new("repo-build needs the repository's directory: --out DIR"))?;
    let label = args.approve.key.as_deref().unwrap_or(KEY);
    let mut signer = SoftSigner::new(label)?;
    let apps = crate::apps::discover()?;
    for arch in args.arches()? {
        let mut packages = Vec::new();
        for app in &apps {
            if !args.apps.is_empty() && !args.apps.iter().any(|name| name == app.name()) {
                continue;
            }
            let Some(path) =
                crate::apps::package(app, arch, args.release, crate::apps::Fresh::Always)?
            else {
                continue;
            };
            let bytes = std::fs::read(&path)?;
            packages.push((crate::apps::package_record(&bytes)?, bytes));
        }
        let dir = Path::new(out).join(arch.name());
        let previous =
            match std::fs::read_to_string(dir.join(INDEX)) {
                Ok(text) => Some(index::parse(&text).map_err(|error| {
                    Error::new(format!("{}: {error}", dir.join(INDEX).display()))
                })?),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            };
        let (index, files) = assemble(arch, previous.as_ref(), &packages, &mut signer)?;
        std::fs::create_dir_all(&dir)?;
        for (name, bytes) in &files {
            std::fs::write(dir.join(name), bytes)?;
        }
        let _ = check_files(arch, &read_dir(&dir)?, &anchors()?)?;
        println!(
            "  {arch}: index {} in {}: {} entries, {} file(s) written, checked",
            index.sequence,
            dir.display(),
            index.entries.len(),
            files.len()
        );
    }
    Ok(())
}

/// `repo-check`.
fn check(args: &Args) -> Result<()> {
    let from = args
        .from
        .as_deref()
        .ok_or_else(|| Error::new("repo-check needs the repository's directory: --from DIR"))?;
    let anchors = anchors()?;
    let mut checked = 0;
    for arch in Arch::ALL {
        let dir = Path::new(from).join(arch.name());
        if !dir.is_dir() {
            continue;
        }
        let index = check_files(arch, &read_dir(&dir)?, &anchors)?;
        println!(
            "  {arch}: index {}, {} entries: every signature, size and digest as pkg reads them",
            index.sequence,
            index.entries.len()
        );
        checked += 1;
    }
    if checked == 0 {
        return Err(Error::new(format!(
            "{from} holds no architecture's directory"
        )));
    }
    Ok(())
}

/// `repo-build` or `repo-check`.
///
/// # Errors
///
/// As [`assemble`] and [`check_files`], a key `pkg` would not trust, or a
/// build that fails.
pub(crate) fn run(command: &str, args: &Args) -> Result<()> {
    if command == "repo-build" {
        build(args)
    } else {
        check(args)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arch, Index, Record, Result, Sign, assemble};

    /// A signer whose manifest is the subject and the security version.
    struct Named;

    impl Sign for Named {
        fn sign(&mut self, subject: &str, version: u32, _: Arch, _: &[u8]) -> Result<Vec<u8>> {
            Ok(format!("{subject} {version}").into_bytes())
        }
    }

    fn record(name: &str, version: &str) -> Record {
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"{name}\"\n\
             license = \"MIT\"\nabi = \"linux\"\narches = [\"x86_64\"]\n\n\
             [[package.files]]\nfrom = \"x\"\nto = \"bin/{name}\"\nmode = \"755\"\n"
        );
        let mut package = ferrix_pkg::manifest::recipe(&text).unwrap().package;
        package.arches = vec!["x86_64".to_owned()];
        Record {
            package,
            files: Vec::new(),
        }
    }

    fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
        files.iter().map(|(name, _)| name.as_str()).collect()
    }

    #[test]
    fn a_first_repository_is_index_1_with_every_package_signed() {
        let packages = [(record("a", "1.0"), b"a one".to_vec())];
        let (index, files) = assemble(Arch::X86_64, None, &packages, &mut Named).unwrap();
        assert_eq!(index.sequence, 1);
        assert_eq!(
            names(&files),
            [
                "a-1.0-x86_64.fxpkg.fxsig",
                "a-1.0-x86_64.fxpkg",
                "index.toml.fxsig",
                "index.toml"
            ]
        );
        assert_eq!(
            files[0].1, b"a 0",
            "a package is signed as its name, version 0"
        );
        assert_eq!(files[2].1, b":index 1", "the index as :index, its sequence");
    }

    #[test]
    fn the_next_index_keeps_what_was_published_and_adds_what_is_new() {
        let one = [(record("a", "1.0"), b"a one".to_vec())];
        let (first, _) = assemble(Arch::X86_64, None, &one, &mut Named).unwrap();
        let more = [
            (record("a", "1.0"), b"a one".to_vec()),
            (record("a", "1.1"), b"a fixed".to_vec()),
            (record("b", "1.0"), b"b one".to_vec()),
        ];
        let (next, files) = assemble(Arch::X86_64, Some(&first), &more, &mut Named).unwrap();
        assert_eq!(next.sequence, 2);
        let entries: Vec<String> = next
            .entries
            .iter()
            .map(|entry| format!("{} {}", entry.name, entry.version))
            .collect();
        assert_eq!(entries, ["a 1.0", "a 1.1", "b 1.0"]);
        assert!(
            !names(&files).contains(&"a-1.0-x86_64.fxpkg"),
            "a version published with the same bytes is not written again"
        );
    }

    #[test]
    fn a_published_version_with_other_bytes_is_refused() {
        let one = [(record("a", "1.0"), b"a one".to_vec())];
        let (first, _) = assemble(Arch::X86_64, None, &one, &mut Named).unwrap();
        let changed = [(record("a", "1.0"), b"a changed".to_vec())];
        let Err(error) = assemble(Arch::X86_64, Some(&first), &changed, &mut Named) else {
            panic!("a changed a 1.0 was taken");
        };
        let why = error.to_string();
        assert!(why.contains("give it a new version"), "{why}");
        let other = Index {
            arch: "aarch64".to_owned(),
            ..first
        };
        assert!(assemble(Arch::X86_64, Some(&other), &one, &mut Named).is_err());
        assert!(assemble(Arch::AArch64, None, &one, &mut Named).is_err());
    }
}
