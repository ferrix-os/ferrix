//! The PCR 9 a boot of an image ends the loader with, worked out on the host
//! from the image's own files (`docs/microkernel/TPM-SEALED-KEYS.md` §3, ledger
//! 11632; ids L.bootpolicy.13-17): what a row compares `tpmd`'s reading with,
//! and what an operator's offline tools seal against.
//!
//! Written apart from the loader's event list (`ferrix-boot-policy`): its own
//! SHA-256 (`crate::sha256`), its own command-line join, the archive read by
//! `ferrix-cpio` as the kernel reads it.
//!
//! The loader extends PCR 9 four times, through `HashLogExtendEvent` over the
//! 32-byte SHA-256 of each item, so the TPM's SHA-256 bank extends by the
//! SHA-256 of that digest. In order:
//!
//! 1. the kernel file as the loader read it (`FERRIX/KERNEL.ELF`);
//! 2. the command line as handed over (11632 T2): `CMDLINE.TXT` and then
//!    `DEFAULTS.TXT`, each trimmed, a file that is missing, empty or not
//!    UTF-8 left out, the two joined by one space;
//! 3. the boot description, `etc/ferrix/partitions` in the initramfs;
//! 4. the partition manager, `sbin/partmgr` in the initramfs.
//!
//! A file the archive does not hold is measured as no bytes. Only the ESP's
//! files are read: `max` boots no slot (SIGNING.md §10.1).

use std::path::Path;

use crate::args::Args;
use crate::task::Task;
use crate::{Error, Result};

pub(crate) const TASKS: &[Task] = &[Task {
    name: "tpm-pcr9",
    help_at: 836,
    help: &[
        "tpm-pcr9      --from <ESP>: the PCR 9 the loader leaves for the kernel, command line, description and manager",
        "              under <ESP>/FERRIX, as a TPM-sealed secret's policy names it (docs/microkernel/TPM-SEALED-KEYS.md §3)",
    ],
    run: |_, args| run(args),
}];

/// The boot description's path in the archive.
pub(crate) const DESCRIPTION: &str = "etc/ferrix/partitions";
/// The partition manager's.
pub(crate) const MANAGER: &str = "sbin/partmgr";

/// The command line the loader hands over from the two files' bytes, either
/// of which may be missing.
pub(crate) fn loader_command_line(cmdline: Option<&[u8]>, defaults: Option<&[u8]>) -> Vec<u8> {
    let mut line = Vec::new();
    for bytes in [cmdline, defaults].into_iter().flatten() {
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if !line.is_empty() {
            line.push(b' ');
        }
        line.extend_from_slice(text.as_bytes());
    }
    line
}

/// PCR 9 after the four events, from zero.
pub(crate) fn pcr9(
    kernel: &[u8],
    command_line: &[u8],
    description: &[u8],
    manager: &[u8],
) -> [u8; 32] {
    let mut pcr = [0_u8; 32];
    for item in [kernel, command_line, description, manager] {
        let measured = crate::sha256::digest(&crate::sha256::digest(item));
        let mut both = Vec::with_capacity(64);
        both.extend_from_slice(&pcr);
        both.extend_from_slice(&measured);
        pcr = crate::sha256::digest(&both);
    }
    pcr
}

/// PCR 9 for the ESP under `esp`.
pub(crate) fn pcr9_of_esp(esp: &Path) -> Result<[u8; 32]> {
    let read = |name: &str| {
        let path = esp.join("FERRIX").join(name);
        std::fs::read(&path).map_err(|error| Error::new(format!("{}: {error}", path.display())))
    };
    let optional = |name: &str| std::fs::read(esp.join("FERRIX").join(name)).ok();
    let kernel = read("KERNEL.ELF")?;
    let archive = read("INITRD.IMG")?;
    let command_line = loader_command_line(
        optional("CMDLINE.TXT").as_deref(),
        optional("DEFAULTS.TXT").as_deref(),
    );
    let description = ferrix_cpio::file_named(&archive, DESCRIPTION.as_bytes()).unwrap_or(&[]);
    let manager = ferrix_cpio::file_named(&archive, MANAGER.as_bytes()).unwrap_or(&[]);
    Ok(pcr9(&kernel, &command_line, description, manager))
}

fn run(args: &Args) -> Result<()> {
    let esp = args
        .from
        .as_deref()
        .ok_or_else(|| Error::new("tpm-pcr9 needs --from <ESP>, the directory holding FERRIX/"))?;
    let pcr = pcr9_of_esp(Path::new(esp))?;
    let hex: String = pcr.iter().map(|byte| format!("{byte:02x}")).collect();
    println!("tpm-pcr9 {hex}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{loader_command_line, pcr9};

    #[test]
    fn the_command_line_is_the_owners_then_the_images_trimmed_and_joined_by_one_space() {
        assert_eq!(
            loader_command_line(Some(b"  console=ttyS0 \n"), Some(b"ferrix.checks=run\n")),
            b"console=ttyS0 ferrix.checks=run"
        );
        assert_eq!(loader_command_line(None, Some(b" a ")), b"a");
        assert_eq!(loader_command_line(Some(b"\n\n"), Some(b"b")), b"b");
        assert_eq!(loader_command_line(Some(&[0xFF, 0xFE]), Some(b"b")), b"b");
        assert_eq!(loader_command_line(None, None), b"");
    }

    #[test]
    fn pcr9_is_the_chain_of_the_four_events() {
        // Worked by hand with the same steps: one event of empty input from
        // zero is SHA-256(zero || SHA-256(SHA-256(""))).
        let empty = crate::sha256::digest(&crate::sha256::digest(b""));
        let mut first = Vec::new();
        first.extend_from_slice(&[0; 32]);
        first.extend_from_slice(&empty);
        let one = crate::sha256::digest(&first);
        let mut chain = one;
        for _ in 0..3 {
            let mut next = Vec::new();
            next.extend_from_slice(&chain);
            next.extend_from_slice(&empty);
            chain = crate::sha256::digest(&next);
        }
        assert_eq!(pcr9(b"", b"", b"", b""), chain);
    }

    #[test]
    fn pcr9_matches_a_value_worked_out_with_pythons_hashlib() {
        // python3: p = 32 zero bytes; for x in (kernel, line, description,
        // manager): p = sha256(p + sha256(sha256(x)))
        let want = "2c73ee5c967f73a0709c354edd58f36e3cac732f1928b06f9d7c2947cde21541";
        let got: String = pcr9(b"kernel", b"line", b"description", b"manager")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn every_item_and_their_order_change_pcr9() {
        let base = pcr9(b"kernel", b"line", b"description", b"manager");
        assert_ne!(base, pcr9(b"kernel!", b"line", b"description", b"manager"));
        assert_ne!(base, pcr9(b"kernel", b"line ", b"description", b"manager"));
        assert_ne!(base, pcr9(b"kernel", b"line", b"description!", b"manager"));
        assert_ne!(base, pcr9(b"kernel", b"line", b"description", b"manager!"));
        assert_ne!(base, pcr9(b"line", b"kernel", b"description", b"manager"));
    }
}
