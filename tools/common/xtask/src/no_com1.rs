//! `cargo xtask test-no-com1`: an x86-64 machine with no serial port says
//! so, and the boot checks that loop a byte through the port say they did
//! not run (F-149, `L.x86_64.288`).
//!
//! The N150 has no COM1: ACPI lists no `PNP0501`, and an I/O read of 0x3f8
//! answers all ones. Its first boot with checks on stopped on G3 (FX-1012),
//! whose byte, looped back through a port that is not there, never came
//! back. This row boots the same image as `test-boot` on a q35 under KVM
//! given `-serial none`, so that nothing decodes COM1's addresses, as there.
//!
//! **Reading a boot with no serial line.** The kernel mirrors its log to the
//! pstore region the loader placed (`docs/POSTMORTEM.md` §3). The row finds
//! the region by its magic at the 2 MiB boundaries the loader places it on,
//! reading the guest's RAM over QMP, then reads the region again until its
//! text holds `FERRIX-BOOT-OK` or a panic, or the timeout passes. The text is
//! kept beside the image as `no-com1-pstore.log`. It requires
//!
//! 1. the console's line to say that no 16550 answers, the scratch register
//!    read back as all ones;
//! 2. G3's line to say NOT RUN with the same reads, and R5's to say NOT RUN
//!    where the kernel builds R5 (a `personality=user` kernel does not);
//! 3. no byte the absent port gave (0xFF) taken as input, which the log
//!    would show echoed;
//! 4. the console's I/O APIC line converted all the same, and the boot to
//!    reach `FERRIX-BOOT-OK` with no panic.
//!
//! The controls: the kernel's look said to have found a port, G3 then runs
//! and the boot stops on FX-1012, as the N150's did; and the receive path
//! reading a port that does not answer, whose 0xFF bytes reach the log.

use std::process::Child;
use std::time::{Duration, Instant};

use ferrix_bootinfo::pstore::{self, HEADER_BYTES, Text};

use crate::args::Args;
use crate::display::Qmp;
use crate::paths::{self, Arch};
use crate::qemu::{PANIC_MARKER, SUCCESS_MARKER};
use crate::task::Task;
use crate::{Error, Result};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-no-com1",
    help_at: 501,
    help: &[
        "test-no-com1     x86_64 with no serial port (-serial none), its log read from pstore over QMP:",
        "                 the console says no 16550 answers, checks G3 and R5 say NOT RUN (F-149)",
    ],
    run: |_, args| test_no_com1(args),
}];

/// The console's line where no port answers.
const NO_PORT: &str = "  console  no 16550 answers at 0x3f8: its scratch register was written 0x5a \
                       and 0xa5 and read back 0xff and 0xff";

/// G3's line where it did not run.
const G3_NOT_RUN: &str = "  iommu    G3 NOT RUN: no 16550 answers at 0x3f8: ";

/// R5's line where it did not run.
const R5_NOT_RUN: &str = "  remap    R5 NOT RUN: no 16550 answers at 0x3f8: ";

/// The line bring-up prints once the console's line is converted.
const CONVERTED: &str = "the console's I/O APIC line converted";

/// The boundary the loader places the region on (`pstore::ALIGN`).
const STEP: u64 = pstore::ALIGN;

/// How much RAM one QMP read saves while the region is looked for.
const CHUNK: u64 = 64 << 20;

/// `cargo xtask test-no-com1`.
fn test_no_com1(args: &Args) -> Result<()> {
    let arch = args.single_arch()?;
    if arch != Arch::X86_64 {
        return Err(Error::new("test-no-com1 boots x86_64: COM1 is a PC's port"));
    }
    let mut booted = args.clone();
    let port = crate::display::free_port()?;
    booted.qmp_port = Some(port);
    // A power-off pauses rather than ends QEMU, so RAM is still there to read.
    booted.keep_ram = true;
    let (image, kernel) = crate::build_image(arch, &booted)?;
    println!(
        "  {arch}: booting with no serial port (timeout {}s); the log is read from pstore",
        booted.timeout
    );
    let mut child = crate::qemu::spawn_without_serial(arch, &image, &kernel, &booted)?;
    let read = read_log(&mut child, port, &booted);
    let _ = child.kill();
    let _ = child.wait();
    let text = read?;
    let kept = paths::build_dir(arch).join("no-com1-pstore.log");
    std::fs::write(&kept, &text)
        .map_err(|error| Error::new(format!("writing {}: {error}", kept.display())))?;
    for line in text.lines().filter(|line| {
        line.starts_with("  console  ")
            || line.contains("NOT RUN")
            || line.contains(CONVERTED)
            || line.contains(PANIC_MARKER)
            || line.contains(SUCCESS_MARKER)
    }) {
        println!("  {arch}: pstore: {line}");
    }
    let user = text.contains("personality=user");
    if let Some(problem) = problem(&text, user) {
        return Err(Error::new(format!(
            "{arch}: {problem}\n  The log read from pstore is in {}",
            kept.display()
        )));
    }
    println!("  {arch}: test-no-com1 passed");
    Ok(())
}

/// Why the log does not show a boot with no port said and G3 and R5 not
/// run, if it does not. `user`: a `personality=user` kernel, which builds no
/// R5.
fn problem(text: &str, user: bool) -> Option<String> {
    if let Some(line) = text.lines().find(|line| line.contains(PANIC_MARKER)) {
        let next = text
            .lines()
            .skip_while(|each| !each.contains(PANIC_MARKER))
            .take(4)
            .collect::<Vec<_>>()
            .join("\n");
        return Some(format!("the boot panicked: `{}`\n{next}", line.trim()));
    }
    if !text.lines().any(|line| line.starts_with(NO_PORT)) {
        return Some(format!("the console never said `{}`", NO_PORT.trim()));
    }
    if !text.lines().any(|line| line.starts_with(G3_NOT_RUN)) {
        return Some(format!("G3 never said `{}...`", G3_NOT_RUN.trim()));
    }
    if !user && !text.lines().any(|line| line.starts_with(R5_NOT_RUN)) {
        return Some(format!("R5 never said `{}...`", R5_NOT_RUN.trim()));
    }
    if text.contains(char::REPLACEMENT_CHARACTER) {
        return Some(
            "bytes the absent port gave as 0xFF were taken as the console's input and echoed \
             into the log"
                .to_owned(),
        );
    }
    if !text.contains(CONVERTED) {
        return Some(format!("bring-up never said `{CONVERTED}`"));
    }
    if !text.contains(SUCCESS_MARKER) {
        return Some(format!("the boot never reached {SUCCESS_MARKER}"));
    }
    None
}

/// The pstore region's text, once it holds the boot's end or a panic, or
/// what it holds at the timeout.
fn read_log(child: &mut Child, port: u16, args: &Args) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    let mut qmp = Qmp::connect(port, Instant::now() + Duration::from_secs(30))?;
    let scratch = paths::build_dir(Arch::X86_64).join("no-com1-ram.bin");
    let memory = u64::from(args.memory) << 20;
    let mut region: Option<u64> = None;
    let mut text = String::new();
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| Error::new(format!("waiting for QEMU: {error}")))?
        {
            return Err(Error::new(format!(
                "QEMU exited with {status} before the log could be read"
            )));
        }
        if region.is_none() {
            region = find_region(&mut qmp, &scratch, memory)?;
            if let Some(at) = region {
                println!("  x86_64: the pstore region is at {at:#x}");
            }
        }
        if let Some(at) = region {
            text = region_text(&mut qmp, &scratch, at)?;
            if text.contains(SUCCESS_MARKER) {
                break;
            }
            if text.contains(PANIC_MARKER) {
                // The report's lines after its first.
                std::thread::sleep(Duration::from_secs(2));
                text = region_text(&mut qmp, &scratch, at)?;
                break;
            }
        }
        if Instant::now() >= deadline {
            if region.is_none() {
                let _ = std::fs::remove_file(&scratch);
                return Err(Error::new(format!(
                    "no pstore region found in the guest's {} MiB within {}s",
                    args.memory, args.timeout
                )));
            }
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let _ = std::fs::remove_file(&scratch);
    Ok(text)
}

/// Save `size` bytes of guest RAM at `address` to `file` and read them.
fn save(qmp: &mut Qmp, file: &std::path::Path, address: u64, size: u64) -> Result<Vec<u8>> {
    let _ = qmp.execute(
        "pmemsave",
        Some(&format!(
            "{{\"val\":{address},\"size\":{size},\"filename\":{}}}",
            crate::display::json_string(&file.display().to_string())
        )),
    )?;
    std::fs::read(file).map_err(|error| Error::new(format!("reading {}: {error}", file.display())))
}

/// Where a region with a valid header starts, looked for at every
/// [`STEP`] of the guest's first `memory` bytes; `None` while there is none.
fn find_region(qmp: &mut Qmp, file: &std::path::Path, memory: u64) -> Result<Option<u64>> {
    let mut base = 0;
    while base < memory {
        let size = CHUNK.min(memory - base);
        let bytes = save(qmp, file, base, size)?;
        let mut offset = 0;
        while offset < size {
            let at = usize::try_from(offset).unwrap_or(usize::MAX);
            if let Some(header) = bytes
                .get(at..at.saturating_add(HEADER_BYTES))
                .and_then(|slice| <&[u8; HEADER_BYTES]>::try_from(slice).ok())
                && header.starts_with(&pstore::MAGIC)
            {
                let len = pstore::HEADER.saturating_add(pstore::u64_at(header, 16));
                if pstore::validate(header, len).is_ok() {
                    return Ok(Some(base + offset));
                }
            }
            offset += STEP;
        }
        base += size;
    }
    Ok(None)
}

/// The text the region at `at` holds now.
fn region_text(qmp: &mut Qmp, file: &std::path::Path, at: u64) -> Result<String> {
    let head = save(qmp, file, at, pstore::HEADER)?;
    let header: &[u8; HEADER_BYTES] = head
        .get(..HEADER_BYTES)
        .and_then(|slice| slice.try_into().ok())
        .ok_or_else(|| Error::new("the region's header was cut short"))?;
    let capacity = pstore::u64_at(header, 16);
    let found =
        pstore::validate(header, pstore::HEADER.saturating_add(capacity)).map_err(|why| {
            Error::new(format!(
                "the region at {at:#x} no longer validates: {why:?}"
            ))
        })?;
    let ring = save(qmp, file, at + pstore::HEADER, capacity)?;
    let (first, second) = Text::of(&ring, &found).parts();
    let mut bytes = first.to_vec();
    bytes.extend_from_slice(second);
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::{NO_PORT, problem};

    /// A boot as the N150 would show it with the fix: every line there.
    fn good() -> String {
        format!(
            "Ferrix\n{NO_PORT}; line status 0xff, data 0xff\n  iommu    G3 NOT RUN: no 16550 \
             answers at 0x3f8: x; y\n  iommu    vt-d unit 0xfed90000: the console's I/O APIC \
             line converted: vector\n  remap    R5 NOT RUN: no 16550 answers at 0x3f8: z\n\
             FERRIX-BOOT-OK\n"
        )
    }

    #[test]
    fn a_boot_that_says_it_all_passes() {
        assert_eq!(problem(&good(), false), None);
    }

    #[test]
    fn a_missing_g3_line_fails() {
        let text = good().replace("G3 NOT RUN", "G3 ran");
        assert!(problem(&text, false).unwrap().contains("G3"));
    }

    #[test]
    fn r5_is_asked_only_of_a_kernel_that_builds_it() {
        let text = good().replace("R5 NOT RUN", "R5 gone");
        assert!(problem(&text, false).unwrap().contains("R5"));
        assert_eq!(problem(&text, true), None);
    }

    #[test]
    fn an_absent_ports_bytes_taken_as_input_fail() {
        let text = good().replace("FERRIX-BOOT-OK", "\u{FFFD}\u{FFFD}\nFERRIX-BOOT-OK");
        assert!(problem(&text, false).unwrap().contains("0xFF"));
    }

    #[test]
    fn a_panic_fails_first() {
        let text = format!("{}FERRIX-PANIC a byte the port received\n", good());
        assert!(problem(&text, false).unwrap().contains("panicked"));
    }

    #[test]
    fn a_port_that_answers_fails() {
        let text = good().replace("no 16550 answers at 0x3f8: its", "a 16550 answers: its");
        assert!(problem(&text, false).unwrap().contains("console"));
    }
}
