//! lode over the network (`src/user/system/linux/lode-net`,
//! `docs/LOGGING.md` §10.2, §10.3): `lode-upload` built for an
//! architecture and carried by the images that send their log on, and
//! `lode-receive` built for this host.

use std::path::PathBuf;

use crate::paths::{self, Arch};
use crate::ports::{Content, File};
use crate::{Error, Result, zinc};

/// The workspace.
const DIR: &str = "src/user/system/linux/lode-net";

/// Where the uploader goes.
pub(crate) const PROGRAM: &str = "bin/lode-upload";

/// Build `lode-upload` for `arch`, or `None` where there is no musl target.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn build(arch: Arch) -> Result<Option<PathBuf>> {
    let Some(target) = zinc::target(arch) else {
        println!("  lode-upload is not built for {arch} yet");
        return Ok(None);
    };
    let target_dir = paths::target_dir().join("lode-net");
    let program = target_dir.join(target).join("release").join("lode-upload");
    crate::builds::Build::guest(
        arch,
        format!("cargo build (lode-upload) --target {target}"),
        paths::workspace_root().join(DIR),
    )
    .args([
        "build",
        "--release",
        "--bin",
        "lode-upload",
        "--bin",
        "lode-live",
        "--target",
        target,
    ])
    .env("CARGO_TARGET_DIR", &target_dir)
    // Build::guest substitutes Ferrousli on supported targets. These
    // self-contained flags serve the remaining targets.
    .env("RUSTFLAGS", zinc::RUSTFLAGS)
    .env(&crate::apps::linker_variable(target), "rust-lld")
    .output(program.with_file_name("lode-live"))
    .output(&program)
    .run()?;
    Ok(Some(program))
}

/// Build `lode-receive` for this host.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn build_receiver() -> Result<PathBuf> {
    let target_dir = paths::target_dir().join("lode-net-host");
    let program = target_dir.join("release").join("lode-receive");
    crate::builds::Build::cargo(
        "cargo build (lode-receive)",
        paths::workspace_root().join(DIR),
    )
    .args(["build", "--release", "--bin", "lode-receive"])
    .env("CARGO_TARGET_DIR", &target_dir)
    .output(&program)
    .run()?;
    Ok(program)
}

/// Pack both senders. Live requires separate policy, keys and a unit.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn carried(arch: Arch) -> Result<Vec<File>> {
    let Some(program) = build(arch)? else {
        return Ok(Vec::new());
    };
    [
        (PROGRAM, program.clone()),
        ("bin/lode-live", program.with_file_name("lode-live")),
    ]
    .into_iter()
    .map(|(path, file)| {
        let bytes = std::fs::read(&file)
            .map_err(|error| Error::new(format!("reading {}: {error}", file.display())))?;
        Ok(File {
            path: path.to_owned(),
            mode: 0o755,
            content: Content::Bytes(bytes),
        })
    })
    .collect()
}
