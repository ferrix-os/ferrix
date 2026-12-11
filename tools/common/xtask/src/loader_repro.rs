//! `cargo xtask loader-repro`: the UEFI loader is reproducible (NS-14, TPM-SEALED-KEYS.md
//! section 14). The loader is measured into PCR 4, which a slot's seal binds by `PolicyPCR`:
//! a loader whose bytes change with nothing in its source changed would make every rebuild a
//! re-key. So the same tree, built twice into two target directories at two paths, must give
//! byte-identical loaders.

use std::path::Path;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, cargo};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "loader-repro",
    help_at: 1232,
    help: &[
        "loader-repro  Build the UEFI loader twice, into two target directories, and require the same bytes",
        "              (PCR 4 is sealed by PolicyPCR: a rebuild that changes the loader forces a re-key)",
    ],
    run: |_, args| loader_repro(args),
}];

/// The first offsets, up to this many, where two loaders differ, said when they do.
const SAID_MOST: usize = 16;

fn loader_repro(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    let root = paths::target_dir().join("loader-repro");
    let mut built = Vec::new();
    for name in ["first", "second"] {
        let dir = root.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let made = cargo::build_loader_in(arch, args.release, Some(&dir))?;
        built.push(read(&made)?);
    }
    let (Some(first), Some(second)) = (built.first(), built.get(1)) else {
        return Err(Error::new("loader-repro: two builds were not made"));
    };
    println!(
        "loader-repro: {} bytes sha256 {}, {} bytes sha256 {}",
        first.len(),
        crate::sha256::hex(first),
        second.len(),
        crate::sha256::hex(second)
    );
    judge(first, second)?;
    println!("loader-repro: PASSED: the same tree gave byte-identical loaders");
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|error| Error::new(format!("{}: {error}", path.display())))
}

/// Equal bytes, or the error naming the lengths and the first offsets that differ.
fn judge(first: &[u8], second: &[u8]) -> Result<()> {
    if first == second {
        return Ok(());
    }
    let offsets: Vec<String> = first
        .iter()
        .zip(second)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .take(SAID_MOST)
        .map(|(at, _)| format!("{at:#x}"))
        .collect();
    Err(Error::new(format!(
        "loader-repro: two builds of one tree differ: {} and {} bytes, first differing offsets {}",
        first.len(),
        second.len(),
        offsets.join(" ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Equal passes; one byte, or a length, differing fails and names the offset.
    #[test]
    fn the_judge_wants_the_same_bytes() {
        assert!(judge(b"MZ\x90\x00", b"MZ\x90\x00").is_ok());
        let why = judge(b"MZ\x90\x00", b"MZ\x91\x00").expect_err("a byte differs");
        assert!(why.to_string().contains("0x2"), "{why}");
        assert!(judge(b"MZ", b"MZ\x00").is_err());
    }
}
