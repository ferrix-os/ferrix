//! `bench-io`: a disk filesystem's rows, timed
//! (`src/tests/linux-rows/src/bin/io-rows.rs`).
//!
//! Boots `io-rows` as init under `bench-rows`' machine over a btrfs volume
//! this makes with `mkfs.btrfs`: a stream of bytes that do not compress and a
//! directory of small files. The volume is attached under `snapshot=on`, so
//! every boot starts from the same one. `--rounds` boots (default 3); each
//! row's figure is the median over them, with its range.

use crate::args::Args;
use crate::ipc::{Host, PIN, host_processors};
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, sem};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "bench-io",
    help_at: 427,
    help: &[
        "bench-io      Boot src/tests/linux-rows' io-rows as init --rounds times (3) and time a btrfs volume's rows:",
        "              streams read and written, small files made, renamed and removed, a mapping written back",
    ],
    run: |_, args| bench_io(args),
}];

/// The stream's bytes.
const STREAM: usize = 256 * 1024 * 1024;
/// The files of `many`.
const MANY: usize = 2000;
/// The bytes of each.
const EACH: usize = 6000;
/// The volume's size.
const VOLUME: u64 = 1024 * 1024 * 1024;
/// The guest's memory in MiB, unless `--memory` says.
const MEMORY: u32 = 2048;

/// Boot `--rounds` times and print every row's median and range.
///
/// # Errors
///
/// No `mkfs.btrfs`, a build or boot that fails, or a program that said an
/// error or did not finish.
fn bench_io(args: &Args) -> Result<()> {
    let mut args = args.clone();
    if !args.smp_given {
        args.smp = 1;
    }
    if args.pin.is_none() && host_processors() > 12 {
        args.pin = Some(PIN.to_owned());
    }
    if !args.memory_given {
        args.memory = MEMORY;
    }
    if args.data_image.is_none() {
        args.data_image = Some(volume()?);
    }
    for arch in args.arches()? {
        let program = sem::build_test("linux-rows", arch, None, false)?.with_file_name("io-rows");
        let mut figures: BTreeMap<String, (usize, Vec<u64>)> = BTreeMap::new();
        for boot in 1..=args.rounds.unwrap_or(3) {
            let host = Host::before(args.pin.as_deref());
            let lines = sem::boot(arch, &program, &args)?;
            println!("  {arch}: boot {boot}: {}", host.after());
            for line in lines
                .iter()
                .filter(|line| line.contains("IO mem ") || line.contains("IO spread "))
            {
                println!("  {arch}: boot {boot}: {}", line.trim());
            }
            finished(arch, &lines)?;
            for (name, ns) in lines.iter().filter_map(|line| row(line)) {
                let order = figures.len();
                figures
                    .entry(name.to_owned())
                    .or_insert((order, Vec::new()))
                    .1
                    .push(ns);
            }
        }
        let mut rows: Vec<_> = figures.into_iter().collect();
        rows.sort_by_key(|(_, (order, _))| *order);
        for (name, (_, mut list)) in rows {
            list.sort_unstable();
            println!(
                "  {arch}: row {name} {} ns an operation, the median of {} boots ({} to {})",
                list.get(list.len() / 2).copied().unwrap_or(0),
                list.len(),
                list.first().copied().unwrap_or(0),
                list.last().copied().unwrap_or(0)
            );
        }
    }
    Ok(())
}

/// The program said it finished, and no error.
fn finished(arch: Arch, lines: &[String]) -> Result<()> {
    let log = paths::build_dir(arch).join("serial.log");
    if let Some(error) = lines.iter().find(|line| line.contains("IO error")) {
        return Err(Error::new(format!(
            "{arch}: io-rows failed: `{}`.\n  Serial output is in {}",
            error.trim(),
            log.display()
        )));
    }
    if lines
        .iter()
        .any(|line| line.trim_end().ends_with("IO done"))
    {
        Ok(())
    } else {
        Err(Error::new(format!(
            "{arch}: io-rows did not finish.\n  Serial output is in {}",
            log.display()
        )))
    }
}

/// A row's name and nanoseconds an operation.
fn row(line: &str) -> Option<(&str, u64)> {
    let mut words = line
        .get(line.find("IO row name=")?..)?
        .split_whitespace()
        .skip(2);
    let name = words.next()?.strip_prefix("name=")?;
    Some((
        name,
        words.next()?.strip_prefix("ns_per_op=")?.parse().ok()?,
    ))
}

/// Bytes that do not compress, the same every time.
fn noise(bytes: usize, mut state: u64) -> Vec<u8> {
    (0..bytes / 8)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect()
}

/// The volume, made once in the build directory.
fn volume() -> Result<PathBuf> {
    let root = paths::workspace_root().join("build").join("bench-io");
    let image = root.join(format!("volume-{STREAM}-{MANY}-{EACH}.img"));
    if image.exists() {
        return Ok(image);
    }
    let tree = root.join("tree");
    let made = |path: &Path, error: std::io::Error| {
        Error::new(format!("making {}: {error}", path.display()))
    };
    let many = tree.join("many");
    std::fs::create_dir_all(&many).map_err(|error| made(&many, error))?;
    let write = |path: PathBuf, bytes: &[u8]| {
        std::fs::write(&path, bytes).map_err(|error| made(&path, error))
    };
    let stream = noise(STREAM, 0x5DEE_CE66_D1CE_4E5B);
    let (words, _) = stream.as_chunks::<8>();
    let sum = words.iter().fold(0_u64, |sum, word| {
        sum.wrapping_add(u64::from_le_bytes(*word))
    });
    write(tree.join("stream"), &stream)?;
    write(tree.join("stream.sum"), sum.to_string().as_bytes())?;
    for index in 0..MANY {
        write(
            many.join(format!("file-{index:05}")),
            &noise(EACH, index as u64 + 1),
        )?;
    }
    // Written beside its place and renamed, so that one half made is not taken.
    let part = image.with_extension("part");
    let file = std::fs::File::create(&part).map_err(|error| made(&part, error))?;
    file.set_len(VOLUME).map_err(|error| made(&part, error))?;
    drop(file);
    let status = Command::new("mkfs.btrfs")
        .args(["--quiet", "--force", "--label", "bench-io", "--rootdir"])
        .arg(&tree)
        .arg(&part)
        .status()
        .map_err(|error| Error::new(format!("running mkfs.btrfs: {error}")))?;
    if !status.success() {
        return Err(Error::new(format!("mkfs.btrfs failed: {status}")));
    }
    let _ = std::fs::remove_dir_all(&tree);
    std::fs::rename(&part, &image).map_err(|error| made(&image, error))?;
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::{noise, row};

    #[test]
    fn a_row_line_gives_its_name_and_figure() {
        let line = "   12.10 | IO row name=read-cold-stream ns_per_op=812 ops=9 mib_per_s=3";
        assert_eq!(row(line), Some(("read-cold-stream", 812)));
        assert_eq!(row("IO mem at=start free_kib=1"), None);
    }

    #[test]
    fn the_noise_is_the_same_twice_and_as_long_as_asked() {
        assert_eq!(noise(64, 3), noise(64, 3));
        assert_eq!(noise(6000, 1).len(), 6000);
    }
}
