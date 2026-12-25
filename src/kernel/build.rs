//! Where the kernel's link script and its load address are named.
//!
//! # Why this is not in `.cargo/config.toml`
//!
//! It was, and it was passed twice. Cargo does not pick one configuration
//! file: it walks from the directory it was invoked in up to the filesystem
//! root and *merges* every `.cargo/config.toml` it finds, joining array values
//! like `rustflags` end to end rather than letting the nearest one win. A
//! checkout that happens to sit inside another checkout therefore links with
//! `-Tkernel/linker/kernel.ld` given twice.
//!
//! A link script given twice is evaluated twice, and the second pass is not a
//! harmless repeat. It re-runs `. = KERNEL_VIRT_BASE` with every input section
//! already consumed by the first, so it emits a second set of output sections,
//! all empty, at the base address. The empty `PROGBITS` ones are discarded;
//! `.bss` is `NOLOAD` and is kept, and it is assigned to the `data` segment —
//! whose `p_memsz` is then computed from a start above it and an end below,
//! and wraps. The kernel links without a warning and the loader rejects it:
//!
//! ```text
//! FERRIX-PANIC loader: the kernel has a malformed segment
//! ```
//!
//! which is `src/lib/platform/elf`'s `validate_segments` doing its job on an image that
//! should never have been produced. `__bss_start`, `__bss_end` and
//! `__kernel_end` resolve into that phantom section too, so anything trusting
//! them would have been wrong in a quieter way.
//!
//! A build script cannot be merged with anything. It runs once per build of
//! this package and emits these flags once, whatever configuration files
//! happen to be above the checkout — which is the property that was wanted
//! from `.cargo/config.toml` and that it cannot offer. The flags that remain
//! there are the codegen ones, where being passed twice means nothing.
//!
//! The path is emitted absolute, from `CARGO_MANIFEST_DIR`, so it also stops
//! depending on which directory cargo was invoked from.

// A build script talks to cargo over stdout; that is the whole interface.
#![allow(
    clippy::print_stdout,
    reason = "stdout is how a build script communicates with cargo"
)]

use std::error::Error;
use std::path::Path;

/// Where the kernel is linked, by word width.
///
/// The same number as `KERNEL_VIRT_BASE` in `src/lib/proto/bootinfo` for that width,
/// and the loader refuses to start a kernel linked anywhere else. Keyed on the
/// width rather than on the architecture because that is what decides it: the
/// 64-bit pair share the top 2 GiB of a 48-bit space, and ARMv7-A takes the
/// top 256 MiB of a 32-bit one. A fourth 64-bit architecture needs no entry
/// here.
const KERNEL_VIRT_BASE_64: &str = "0xffffffff80000000";
/// As above, for MIPS64: the last gibibyte, since the one before it is not
/// translated there.
const KERNEL_VIRT_BASE_MIPS64: &str = "0xffffffffc0000000";
/// As above, for a 32-bit target.
const KERNEL_VIRT_BASE_32: &str = "0xf0000000";

/// An `Err` here fails the build with the message, which is what a build
/// script that cannot work out where the kernel goes should do. Returning one
/// rather than panicking because the workspace lint table denies `panic!`,
/// `unwrap` and `exit` in this tree, build scripts included.
fn main() -> Result<(), Box<dyn Error>> {
    // The one build script of the kernel's crates (`docs/KERNEL-CRATES.md`,
    // ledger 3282 (K1), (K2)): each gets the same flags as cfgs, and only the
    // binary links. Any other package naming this script is refused.
    match std::env::var("CARGO_PKG_NAME")?.as_str() {
        "ferrix-kernel" => {}
        // Pure service crates can also be tested on the host without an image profile.
        "ferrix-kernel-interfaces"
        | "ferrix-kernel-driver-catalog"
        | "ferrix-kernel-pci-hosts"
        | "ferrix-kernel-first-image"
        | "ferrix-kernel-partition-memory"
        | "ferrix-kernel-partition-devices"
        | "ferrix-kernel-boot-authority" => {
            if std::env::var("TARGET")? != std::env::var("HOST")? {
                let _ = build_flags()?;
            }
            return Ok(());
        }
        "ferrix-kernel-core" | "ferrix-kernel-item" | "ferrix-kernel-raised-checks" => {
            let _ = build_flags()?;
            println!("cargo::rerun-if-changed=../build.rs");
            return Ok(());
        }
        // The load's root built for linuxd, and the shim under it
        // (docs/microkernel/M5-LIFT.md §1); an optional part under
        // src/kernel/extensions/<name>/ (docs/microkernel/CRATE-SPLIT.md §2.1).
        "ferrix-lift-core" | "ferrix-lift-item" | "ferrix-kernel-settings" => {
            let _ = build_flags()?;
            println!("cargo::rerun-if-changed=../../build.rs");
            return Ok(());
        }
        // An optional part's lift twin, in the part's own lift/ directory, and
        // a part one group deeper (`board/<name>/`).
        // The Linux personality is a part of that depth too
        // (`personality/linux/`, S5 of the crate split).
        "ferrix-lift-settings"
        | "ferrix-kernel-load"
        | "ferrix-kernel-board-stm32mp1"
        | "ferrix-kernel-board-gs201-usb"
        | "ferrix-kernel-board-gs201-watchdog"
        | "ferrix-kernel-board-stm32-usart"
        | "ferrix-kernel-logctl"
        | "ferrix-kernel-net-ring" => {
            let _ = build_flags()?;
            println!("cargo::rerun-if-changed=../../../build.rs");
            return Ok(());
        }
        // A twin one group deeper (`device/<name>/lift/`).
        "ferrix-lift-logctl" | "ferrix-lift-net-ring" | "ferrix-lift-load" => {
            let _ = build_flags()?;
            println!("cargo::rerun-if-changed=../../../../build.rs");
            return Ok(());
        }
        other => {
            return Err(format!(
                "src/kernel/build.rs is the kernel's crates' build script, not {other}'s"
            )
            .into());
        }
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR")?;
    let script = Path::new(&manifest).join("linker").join("kernel.ld");

    let width = std::env::var("CARGO_CFG_TARGET_POINTER_WIDTH")?;
    let base = match width.as_str() {
        "64" if std::env::var("CARGO_CFG_TARGET_ARCH")? == "mips64" => KERNEL_VIRT_BASE_MIPS64,
        "64" => KERNEL_VIRT_BASE_64,
        "32" => KERNEL_VIRT_BASE_32,
        other => {
            return Err(format!("the kernel has no load address for a {other}-bit target").into());
        }
    };

    // The `--defsym` comes before the `-T`, so the symbol exists before the
    // script names it. A build that loses the definition fails to link rather
    // than producing an image at address zero.
    let flags = build_flags()?;

    println!("cargo::rustc-link-arg-bins=--defsym=KERNEL_VIRT_BASE={base}");
    println!("cargo::rustc-link-arg-bins=-T{}", script.display());
    for argument in relocatable_link(&flags)? {
        println!("cargo::rustc-link-arg-bins={argument}");
    }

    // Relink when the script changes. Without this a script edit is invisible:
    // cargo reruns a build script only when something it declares has changed,
    // and by default that is the script's own source.
    println!("cargo::rerun-if-changed={}", script.display());
    println!("cargo::rerun-if-changed=build.rs");

    // Pid 1's program, script and commands are not built in: an image carries
    // them in its initramfs under `.ferrix/init/` (`src/kernel/core/init.rs`),
    // so that one kernel serves every test and a different init is a new
    // initramfs rather than a new kernel (stage 20, 2026-10-04).
    Ok(())
}

/// What makes the image movable, so that the loader can put it somewhere new
/// each boot (KASLR, `docs/certification/SPECULATION.md` section 6): nothing
/// when it is built `--mitigations off`, which is a fixed-address image as
/// it always was.
///
/// * **x86-64 and AArch64** link a static PIE, whose `.rela.dyn` the loader
///   applies. `-pie` comes after the `-no-pie` `.cargo/config.toml` gives
///   every x86-64 program, and wins. AArch64 code is built for the static
///   model, which on that architecture addresses everything relative to the
///   program counter, so only the words that hold addresses need moving and
///   lld can write them as `R_AARCH64_RELATIVE`. Some of those words are in
///   read-only data, hence `-z notext`: the loader patches the image before
///   it maps it, so which pages are writable later does not matter to it.
/// * **ARMv7-A** cannot be a PIE. The target's precompiled `core` builds
///   addresses with `movw`/`movt` pairs, which no dynamic relocation
///   expresses, so the link fails. It is linked at its fixed address and
///   keeps its relocations with `--emit-relocs`; the loader applies the
///   absolute ones (`ferrix_elf::Elf::fixups`).
fn relocatable_link(flags: &[(String, String)]) -> Result<&'static [&'static str], Box<dyn Error>> {
    if flags
        .iter()
        .any(|(flag, value)| flag == "mitigations" && value == "off")
    {
        return Ok(&[]);
    }
    Ok(match std::env::var("CARGO_CFG_TARGET_ARCH")?.as_str() {
        "x86_64" => &["-pie", "--no-dynamic-linker"],
        "aarch64" => &["-pie", "--no-dynamic-linker", "-znotext"],
        "arm" => &["--emit-relocs"],
        // Not moved yet: the loader puts it where it is linked.
        "mips" | "mips64" => &[],
        // As AArch64: a static PIE whose read-only data holds absolute
        // pointers too, the loader applying its R_RISCV_RELATIVE fixups.
        "riscv64" => &["-pie", "--no-dynamic-linker", "-znotext"],
        other => return Err(format!("the kernel does not know how to move on {other}").into()),
    })
}

/// The build flags (`docs/BUILD-FLAGS.md`): what xtask resolved from the
/// kernel's profile and any `--set`, made into the running kernel crate's
/// `cfg`s (each of the kernel's crates runs this script), and
/// every declared flag and value made into its `--check-cfg`s.
///
/// xtask gives them in two variables: `FERRIX_BUILD_FLAGS`, the chosen
/// `name=value` words (`profile` and `level` among them), and
/// `FERRIX_FLAG_VALUES`, each declared flag as `name=a,b,c`. They become
/// `cfg(ferrix_<name> = "<value>")` for the kernel's crates alone: a flag is
/// read only in them (rule 6 b), and no other library is ever compiled with one,
/// so none can take a branch on it. The workspace denies `unexpected_cfgs`,
/// so a `cfg` naming a flag or value not declared fails the build. Without
/// the variables the build is refused: a kernel without its flags would
/// compute no `build` line, and is no configuration anybody declared.
fn build_flags() -> Result<Vec<(String, String)>, Box<dyn Error>> {
    // A row's image alone, and linuxd's crates alone (ledger 6268, L9).
    println!("cargo::rustc-check-cfg=cfg(ferrix_row_driver_kill)");
    println!("cargo::rerun-if-env-changed=FERRIX_ROW_DRIVER_KILL");
    if std::env::var_os("FERRIX_ROW_DRIVER_KILL").is_some()
        && std::env::var("CARGO_PKG_NAME").is_ok_and(|name| name.starts_with("ferrix-lift-"))
    {
        println!("cargo::rustc-cfg=ferrix_row_driver_kill");
    }
    println!("cargo::rerun-if-env-changed=FERRIX_BUILD_FLAGS");
    println!("cargo::rerun-if-env-changed=FERRIX_FLAG_VALUES");
    let (Ok(chosen), Ok(declared)) = (
        std::env::var("FERRIX_BUILD_FLAGS"),
        std::env::var("FERRIX_FLAG_VALUES"),
    ) else {
        return Err(
            "the kernel is built through `cargo xtask`, which gives it its build flags \
                    (FERRIX_BUILD_FLAGS and FERRIX_FLAG_VALUES; docs/BUILD-FLAGS.md)"
                .into(),
        );
    };
    let mut values: Vec<(String, Vec<String>)> = Vec::new();
    for word in declared.split_whitespace() {
        let (name, list) = word
            .split_once('=')
            .ok_or_else(|| format!("FERRIX_FLAG_VALUES: `{word}` is not name=a,b"))?;
        let list: Vec<String> = list.split(',').map(str::to_owned).collect();
        for item in std::iter::once(name).chain(list.iter().map(String::as_str)) {
            plain(item)?;
        }
        let quoted: Vec<String> = list.iter().map(|value| format!("\"{value}\"")).collect();
        println!(
            "cargo::rustc-check-cfg=cfg(ferrix_{name}, values({}))",
            quoted.join(", ")
        );
        values.push((name.to_owned(), list));
    }
    let mut flags = Vec::new();
    for word in chosen.split_whitespace() {
        let (name, value) = word
            .split_once('=')
            .ok_or_else(|| format!("FERRIX_BUILD_FLAGS: `{word}` is not name=value"))?;
        let known = values
            .iter()
            .any(|(flag, list)| flag == name && list.iter().any(|item| item == value));
        if !known
            || flags
                .iter()
                .any(|(flag, _): &(String, String)| flag == name)
        {
            return Err(
                format!("FERRIX_BUILD_FLAGS: `{word}` is undeclared or given twice").into(),
            );
        }
        // linuxd carries no boot checks of the kernel's: the load's own checks
        // drive a ring-0 harness (docs/microkernel/M5-LIFT.md §1).
        let lifted = std::env::var("CARGO_PKG_NAME")?.starts_with("ferrix-lift-");
        let value = if lifted && name == "checks" {
            "off"
        } else {
            value
        };
        println!("cargo::rustc-cfg=ferrix_{name}=\"{value}\"");
        flags.push((name.to_owned(), value.to_owned()));
        // The one predicate for the fast path's code (BF6, ledger 1001 (1)): the
        // flag on x86-64. Never retyped at a site.
        println!("cargo::rustc-check-cfg=cfg(ferrix_fast_ipc)");
        // As it, for K1's fast path, whose code is x86-64's (ledger 1001 (1)).
        println!("cargo::rustc-check-cfg=cfg(ferrix_fast_restricted)");
        if name == "restricted_fastpath"
            && value == "on"
            && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
        {
            println!("cargo::rustc-cfg=ferrix_fast_restricted");
        }
        if name == "ipc_fastpath"
            && value == "on"
            && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
        {
            println!("cargo::rustc-cfg=ferrix_fast_ipc");
        }
    }
    if let Some((missing, _)) = values
        .iter()
        .find(|(flag, _)| !flags.iter().any(|(name, _)| name == flag))
    {
        return Err(format!("FERRIX_BUILD_FLAGS gives no value for `{missing}`").into());
    }
    manifest_flags_agree(&flags)?;
    let personality = flags
        .iter()
        .find(|(name, _)| name == "personality")
        .map_or("", |(_, value)| value.as_str());
    load_built(personality)?;
    Ok(flags)
}

/// The flags a manifest keys a dependency table on, which xtask gives rustc
/// on its command line too: xtask's `cargo.rs` and `check-ferrocene-rust.py`
/// hold the same list, and `check-build-flags.py` fails if the three differ.
const MANIFEST_FLAGS: [&str; 6] = [
    "personality",
    "linux_abi",
    "board_glue",
    "board_watchdog",
    "board_uart",
    "dma_queues",
];

/// The flags a manifest keys a dependency table on reach rustc's command
/// line too, since Cargo decides such a table from there, never from what
/// this script prints (docs/microkernel/CORE-WITHOUT-EXTENSIONS.md §2;
/// ledger 9212 M2). Cargo hands a script the values it saw as
/// `CARGO_CFG_FERRIX_<FLAG>`, several joined by commas. Exactly the one
/// value this script was handed passes: none (no `--cfg`, so every keyed
/// table is left out), another value, or two at once (both `cfg`s true, so
/// both tables would build) would link one kernel and compile another, and
/// each is refused by name.
fn manifest_flags_agree(flags: &[(String, String)]) -> Result<(), Box<dyn Error>> {
    for flag in MANIFEST_FLAGS {
        let handed = flags
            .iter()
            .find(|(name, _)| name == flag)
            .map_or("", |(_, value)| value.as_str());
        let variable = format!("CARGO_CFG_FERRIX_{}", flag.to_uppercase());
        let wrong = match std::env::var(&variable) {
            Ok(seen) if seen == handed => continue,
            Ok(seen) if seen.contains(',') => format!("two values at once, `{seen}`,"),
            Ok(seen) => format!("`{seen}`"),
            Err(_) => "no value (no --cfg)".to_owned(),
        };
        return Err(format!(
            "{flag}={handed} in FERRIX_BUILD_FLAGS, but cargo was given {wrong} for \
             cfg(ferrix_{flag}): the kernel's manifests would follow another value than \
             its code (docs/microkernel/CORE-WITHOUT-EXTENSIONS.md)"
        )
        .into());
    }
    Ok(())
}

/// Where this crate finds the load, derived here alone: never a flag, never
/// reachable by `--set` (docs/microkernel/M5-LIFT.md §1): `ring0` in a kernel
/// that holds it, `none` in one that does not, `lift` in the crates built for
/// linuxd, whichever the package says.
fn load_built(personality: &str) -> Result<(), Box<dyn Error>> {
    println!(
        "cargo::rustc-check-cfg=cfg(ferrix_load_built, values(\"ring0\", \"none\", \"lift\"))"
    );
    let package = std::env::var("CARGO_PKG_NAME")?;
    let built = if package.starts_with("ferrix-lift-") {
        "lift"
    } else {
        match personality {
            "kernel" => "ring0",
            "user" | "none" => "none",
            other => return Err(format!("personality={other}: no place for the load").into()),
        }
    };
    println!("cargo::rustc-cfg=ferrix_load_built=\"{built}\"");
    // The shape of what this crate is built into: `micro` for the ring-0 crates
    // of a `personality=user` kernel (`docs/microkernel/M6.md`), `hybrid` for every
    // other, the crates built for linuxd among them.
    println!("cargo::rustc-check-cfg=cfg(ferrix_shape, values(\"micro\", \"hybrid\"))");
    let shape = if personality == "user" && built != "lift" {
        "micro"
    } else {
        "hybrid"
    };
    println!("cargo::rustc-cfg=ferrix_shape=\"{shape}\"");
    // Only the micro kernels on these two targets narrow the set. In particular
    // linuxd's lifted crates keep the same build as the hybrid kernel.
    let target = std::env::var("CARGO_CFG_TARGET_ARCH")?;
    let arm = shape == "micro" && target == "aarch64";
    let pc = shape == "micro" && target == "x86_64";
    println!("cargo::rustc-check-cfg=cfg(ferrix_iommu_pc)");
    println!("cargo::rustc-check-cfg=cfg(ferrix_iommu_smmu)");
    println!("cargo::rustc-check-cfg=cfg(ferrix_iommu_riscv)");
    if !arm {
        println!("cargo::rustc-cfg=ferrix_iommu_pc");
    }
    if !pc {
        println!("cargo::rustc-cfg=ferrix_iommu_smmu");
    }
    if !arm && !pc {
        println!("cargo::rustc-cfg=ferrix_iommu_riscv");
    }
    Ok(())
}

/// A flag's or value's name: lower case, digits and `_`, which is all a `cfg`
/// and the boot line carry.
fn plain(word: &str) -> Result<(), Box<dyn Error>> {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        Ok(())
    } else {
        Err(
            format!("a build flag's name or value `{word}` is not lower case, digits and `_`")
                .into(),
        )
    }
}
