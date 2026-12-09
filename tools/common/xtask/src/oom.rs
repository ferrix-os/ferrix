//! `cargo xtask test-oom`: a machine out of memory kills the program that filled
//! it, gives its memory back and stays up (`docs/OOM-REAPER.md` §3; the N150
//! under `max`, 2026-12-09, where a web helper's shared memory took the box).
//!
//! Four boots, each with `rig` (`tools/common/game/rig.c`) as the shell's
//! programs: a bystander (`rig nap`) started first, then a hog, then what must
//! still work after it: a take of 256 MiB where the hog's memory had to come back,
//! twenty processes started, and the bystander alive. Their pids are read from the
//! log (`nap: pid N`, `hog: pid N`): under `present` the boot's own checks start
//! processes first, so neither is a fixed number, and they make OOM kills of their
//! own, so a case's lines are judged from the script's start on.
//!
//! * `anon`: anonymous memory until the OOM kill takes the hog;
//! * `shm-cap`: `/dev/shm` files until the tmpfs's size, half of memory, ends the
//!   hog with `SIGBUS` and nobody is killed;
//! * `sysv`: System V segments, never removed, until the kill takes the hog and its
//!   segments go with it;
//! * `orphans`: eight `/dev/shm` files kept, then anonymous memory until the kill;
//!   a second bystander maps one file once the hog is dead, and after the quiet
//!   delay (`shm_orphans::QUIET_SECONDS`, five minutes) the seven others are
//!   unlinked, said by name, and the mapped one is kept.

use crate::args::Args;
use crate::paths::Arch;
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, ports, qemu, shell, zinc};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-oom",
    help_at: 656,
    help: &[
        "test-oom      A machine out of memory kills the hog, gives its memory back and stays up: four boots of",
        "              rig hogs (anonymous memory, /dev/shm against its size, SysV segments, /dev/shm files a killed",
        "              hog leaves, freed after five quiet minutes unless mapped), each with a bystander that must",
        "              live and 256 MiB and twenty processes to be had after (x86_64; 2 GiB unless --memory)",
    ],
    run: |_, args| test_oom(args),
}];

/// The machine unless `--memory` says otherwise.
const MEMORY: u32 = 2048;

/// Where the bystander leaves its pid for `rig alive`.
const BYSTANDER: &str = "/tmp/oom-bystander.pid";

/// The status a boot's script exits with when its last step worked, and when not.
const DONE: &str = "16";
const NOT_DONE: &str = "17";

/// One boot: its name, its hog's steps, and what its log must and must not hold.
struct Case {
    name: &'static str,
    steps: &'static [&'static str],
    /// Lines that must be there, each a substring of one log line; `{hog}` and
    /// `{bystander}` stand for their pids. The first that is missing is the one
    /// said, so the line a control removes comes first.
    must: &'static [&'static str],
    /// Substrings no line may hold.
    never: &'static [&'static str],
    /// Seconds the boot may take.
    timeout: u64,
}

/// The four boots.
const CASES: &[Case] = &[
    Case {
        name: "anon",
        steps: &["/bin/rig anonhog"],
        must: &["oom      pid {hog} killed"],
        never: &["oom      pid {bystander} killed"],
        timeout: 300,
    },
    Case {
        name: "shm-cap",
        steps: &["/bin/rig shmhog 25"],
        must: &["pid {hog} ended by signal 7"],
        never: &["oom      pid"],
        timeout: 300,
    },
    Case {
        name: "sysv",
        steps: &["/bin/rig sysvhog 25"],
        must: &[
            "SysV segments removed",
            "oom      pid {hog}'s ",
            "oom      pid {hog} killed",
        ],
        never: &["oom      pid {bystander} killed"],
        timeout: 300,
    },
    Case {
        name: "orphans",
        steps: &[
            "/bin/rig mixhog 8",
            "/bin/rig shmmap rig-mix-0 &",
            "/bin/rig nap 330000",
            "/bin/rig shmcount",
        ],
        must: &[
            "unlinked after 300 s unused",
            "/dev/shm/rig-mix-7, 25600 KiB, made by pid {hog} killed for memory: unlinked",
            "shmcount: 1 files in /dev/shm",
            "oom      pid {hog} killed",
        ],
        never: &[
            "oom      pid {bystander} killed",
            "/dev/shm/rig-mix-0, 25600 KiB, made by",
        ],
        timeout: 700,
    },
];

/// The script of `case`: the bystander, the hog, then what must work after.
fn script(case: &Case) -> String {
    let mut script = format!("/bin/rig nap 1800000 {BYSTANDER} &\n");
    for step in case.steps {
        script.push_str(step);
        script.push('\n');
    }
    script.push_str("echo oom-hog-ended\n");
    script.push_str(&format!(
        "if /bin/rig take 256 && /bin/rig spawn 20 1 0 && /bin/rig alive {BYSTANDER}; then exit {DONE}; \
         else exit {NOT_DONE}; fi\n"
    ));
    script
}

/// Boot every case and judge each.
///
/// # Errors
///
/// When an image cannot be built, a boot fails, or a case's log is not as it says.
pub(crate) fn test_oom(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    if args.arches()?.iter().any(|&asked| asked != arch) {
        return Err(Error::new(
            "test-oom runs on x86-64 only: rig is built with the host's compiler",
        ));
    }
    let shell =
        zinc::built(arch)?.ok_or_else(|| Error::new("zinc could not be built for x86-64"))?;
    let loader = cargo::build_loader(arch, args.release)?;
    let natives = native::build(arch, args.release)?;
    let rig = ports::File {
        path: "bin/rig".to_owned(),
        mode: 0o755,
        content: ports::Content::Bytes(crate::game_rig::build_rig()?),
    };
    let archive = initramfs::build(None, &natives, None, &[rig])?;
    for case in CASES {
        let mut booted = args.clone();
        if !booted.memory_given {
            booted.memory = MEMORY;
        }
        if !booted.timeout_given {
            booted.timeout = case.timeout;
        }
        let kernel = cargo::build_kernel_with_init(arch, args.release, &shell, &script(case))?;
        let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
        println!("  {arch}: test-oom {}: {} MiB", case.name, booted.memory);
        let lines = qemu::watch_then(arch, &image, &kernel, &booted, shell::EXITED, |_| Ok(()))?;
        judge(arch, case, &lines)?;
    }
    println!("  {arch}: test-oom passed: {} boots", CASES.len());
    Ok(())
}

/// The pid a line starting `prefix` names: `nap: pid N`, `hog: pid N`.
fn said(lines: &[String], prefix: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        let pid = line.trim().strip_prefix(prefix)?.trim();
        (!pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit())).then(|| pid.to_owned())
    })
}

/// Whether `case`'s boot said every line it must, none it must not, and ended
/// with the steps after the hog done.
fn judge(arch: Arch, case: &Case, lines: &[String]) -> Result<()> {
    // Only what came once the script began: under `present` the boot's own checks
    // make OOM kills of their own (a cgroup's `memory.max`, the machine's) first.
    let begun = lines
        .iter()
        .position(|line| {
            let line = line.trim();
            line.starts_with("nap: pid ") || line.starts_with("hog: pid ")
        })
        .unwrap_or(lines.len());
    let lines = lines.get(begun..).unwrap_or_default();
    for line in lines.iter().map(|line| line.trim()) {
        if line.contains("oom      ")
            || line.starts_with("shmcount: ")
            || line.starts_with("alive: ")
            || line.starts_with("nap: pid ")
            || line.starts_with("hog: pid ")
        {
            println!("  {arch}: {}: {line}", case.name);
        }
    }
    let (Some(bystander), Some(hog)) = (said(lines, "nap: pid "), said(lines, "hog: pid ")) else {
        return Err(Error::new(format!(
            "{arch}: test-oom {}: the bystander's or the hog's pid was never said",
            case.name
        )));
    };
    let named = |text: &str| {
        text.replace("{hog}", &hog)
            .replace("{bystander}", &bystander)
    };
    for wanted in case.must.iter().map(|wanted| named(wanted)) {
        if !lines.iter().any(|line| line.contains(&wanted)) {
            return Err(Error::new(format!(
                "{arch}: test-oom {}: no line says `{wanted}`",
                case.name
            )));
        }
    }
    for refused in case.never.iter().map(|refused| named(refused)) {
        if let Some(line) = lines.iter().find(|line| line.contains(&refused)) {
            return Err(Error::new(format!(
                "{arch}: test-oom {}: a line says `{refused}`: {}",
                case.name,
                line.trim()
            )));
        }
    }
    // The hog is the only process a kill may take once the script began: the
    // bystander, the shell and init are not the ones to go.
    let only = format!("oom      pid {hog} killed");
    if let Some(line) = lines.iter().find(|line| {
        line.split_once("oom      pid ").is_some_and(|(_, rest)| {
            rest.split_once(' ')
                .is_some_and(|(_, after)| after.starts_with("killed"))
        }) && !line.contains(&only)
    }) {
        return Err(Error::new(format!(
            "{arch}: test-oom {}: a process killed besides the hog (pid {hog}): {}",
            case.name,
            line.trim()
        )));
    }
    let exited = lines
        .iter()
        .find_map(|line| line.trim().strip_prefix(shell::EXITED))
        .map(str::trim);
    if exited != Some(DONE) {
        return Err(Error::new(format!(
            "{arch}: test-oom {}: after the hog, 256 MiB, twenty processes and the bystander were \
             not all had (the shell exited with {})",
            case.name,
            exited.unwrap_or("nothing")
        )));
    }
    println!(
        "  {arch}: test-oom {}: the hog ended as it should, the bystander lives, 256 MiB and twenty \
         processes had after",
        case.name
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_case_needs_its_lines_none_of_its_refused_ones_and_the_status() {
        let anon = &CASES[0];
        let good = lines(
            "nap: pid 812\nhog: pid 813\n  oom      pid 813 killed, 9 pages resident\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, anon, &good).is_ok());
        let bystander = lines(
            "nap: pid 812\nhog: pid 813\n  oom      pid 813 killed, 9 pages resident\n\
             \x20 oom      pid 812 killed, 1 pages resident\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, anon, &bystander).is_err());
        let after = lines(
            "nap: pid 812\nhog: pid 813\n  oom      pid 813 killed, 9 pages resident\n\
             init     the shell exited with 17",
        );
        assert!(judge(Arch::X86_64, anon, &after).is_err());
        let checks_first = lines(
            "  oom      pid 39 killed, 319 pages resident, for a fault past its cgroup's memory.max\n\
             nap: pid 826\nhog: pid 825\n  oom      pid 825 killed, 9 pages resident\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, anon, &checks_first).is_ok());
        let shm_cap = &CASES[1];
        let capped = lines(
            "  oom      pid 39 killed, 319 pages resident, for a fault past its cgroup's memory.max\n\
             hog: pid 825\nnap: pid 826\n  pid 825 ended by signal 7\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, shm_cap, &capped).is_ok());
        let another = lines(
            "nap: pid 4\nhog: pid 3\n  oom      pid 2 killed, 407 pages resident\n\
             \x20 oom      pid 3 killed, 9 pages resident\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, anon, &another).is_err());
        let unsaid = lines(
            "  oom      pid 813 killed, 9 pages resident\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, anon, &unsaid).is_err());
        assert!(
            judge(
                Arch::X86_64,
                anon,
                &lines("nap: pid 812\nhog: pid 813\ninit     the shell exited with 16")
            )
            .is_err()
        );
    }

    #[test]
    fn every_script_starts_the_bystander_first_and_checks_it_last() {
        for case in CASES {
            let script = script(case);
            assert!(
                script.starts_with("/bin/rig nap 1800000 /tmp/oom-bystander.pid &\n"),
                "{}",
                case.name
            );
            assert!(
                script.contains("/bin/rig alive /tmp/oom-bystander.pid"),
                "{}",
                case.name
            );
        }
    }
}
