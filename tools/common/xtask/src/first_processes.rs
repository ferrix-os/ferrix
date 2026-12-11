//! `cargo xtask test-first-processes --personality user`: the kernel's first processes
//! (`docs/microkernel/BOOT-AUTHORITY.md` §6).

use crate::args::Args;
use crate::check::python_with;
use crate::paths;
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, qemu};

/// The tasks.
pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "test-first-processes",
        help_at: 1222,
        help: &[
            "test-first-processes  Boot --personality user: the manager, devmgr and linuxd, each with its row, and each one's death",
        ],
        run: |_, args| test_first_processes(args),
    },
    Task {
        name: "test-services",
        help_at: 1223,
        help: &[
            "test-services  A native service of two units under a personality=user profile (max): each its row, a channel made",
            "              at each start, and the whole service ended and started again on a unit's death until it stays down",
        ],
        run: |_, args| test_services(args),
    },
];

/// The file `SERVER_ROW` describes, generated and judged against the images.
fn described(root: &std::path::Path, row: &str) -> Result<crate::ports::File> {
    let toml = root.join("partitions.toml");
    std::fs::write(&toml, row).map_err(|e| Error::new(e.to_string()))?;
    let out = root.join("partitions");
    let (toml, root_text, out_text) = (
        toml.display().to_string(),
        root.display().to_string(),
        out.display().to_string(),
    );
    python_with(
        "tools/common/gen/gen-partitions.py",
        &[toml.as_str(), root_text.as_str(), out_text.as_str()],
    )?;
    python_with(
        "tools/common/check/check-partitions.py",
        &[out_text.as_str(), root_text.as_str()],
    )?;
    Ok(crate::ports::File {
        path: "etc/ferrix/partitions".to_owned(),
        mode: 0o644,
        content: crate::ports::Content::Bytes(
            std::fs::read(&out).map_err(|e| Error::new(e.to_string()))?,
        ),
    })
}

fn test_first_processes(args: &Args) -> Result<()> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Err(Error::new("test-first-processes is for --personality user"));
    }
    for arch in args.arches()? {
        let loader = cargo::build_loader(arch, args.release)?;
        let kernel = cargo::build_kernel(arch, args.release)?;
        let target = paths::target_dir();
        let mut natives = native::build(arch, args.release)?;
        natives.push(native::build_one(
            arch,
            args.release,
            &target,
            &native::PARTITION_HELLO,
        )?);
        let root = target.join("first-processes");
        let image_dir = root.join("sbin");
        std::fs::create_dir_all(&image_dir).map_err(|e| Error::new(e.to_string()))?;
        let hello = natives
            .iter()
            .find(|built| built.name == "partition-hello")
            .ok_or_else(|| Error::new("partition-hello was not built"))?;
        std::fs::write(image_dir.join("partition-hello"), &hello.bytes)
            .map_err(|e| Error::new(e.to_string()))?;
        let plain =
            "[[partition]]\nname = \"hello\"\nimage = \"sbin/partition-hello\"\nrestarts = 1\n";
        let carried = [described(&root, plain)?];
        let initramfs = initramfs::build(None, &natives, None, &carried)?;
        let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
        qemu::test_first_processes(arch, &image, &kernel, args)?;
        // A description's refusals and its filter (BA.2, BA.3, L.object.322, 323), each
        // on x86-64's machine, where edu is at 02:00.0.
        if arch == paths::Arch::X86_64 {
            let device = |bdf: u32| {
                format!(
                    "{plain}[[partition.devices]]\nkind = \"pci\"\nbdf = {bdf}\nvendor = 4660\ndevice = 4584\n"
                )
            };
            let held = [described(&root, &device(0x0200))?];
            let initramfs = initramfs::build(None, &natives, None, &held)?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_first_processes_held(arch, &image, &kernel, args)?;
            // A device that asks for a certified driver: the description adds the flag, the
            // checker lets it by, and the manager holds a node held to K14's grant (ledger
            // 6564 Y.1, reversed at 6803 (iv)).
            let mut needs = described(&root, &device(0x0200))?;
            if let crate::ports::Content::Bytes(bytes) = &mut needs.content
                && let Some(flag) = bytes.get_mut(16 + 168 + 4)
            {
                *flag = 1;
            }
            let initramfs = initramfs::build(None, &natives, None, &[needs])?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_first_processes_needs(arch, &image, &kernel, args)?;
            let no_such = [described(&root, &device(0x7700))?];
            let initramfs = initramfs::build(None, &natives, None, &no_such)?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_description_stops(arch, &image, &kernel, args, "a device matches no node")?;
            // q35's host bridge: on the root bus with every other function there (BA.3).
            let on_a_shared_bus = format!(
                "{plain}[[partition.devices]]\nkind = \"pci\"\nbdf = 0\nvendor = 32902\ndevice = 10688\n"
            );
            let shared = [described(&root, &on_a_shared_bus)?];
            let initramfs = initramfs::build(None, &natives, None, &shared)?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_description_stops(
                arch,
                &image,
                &kernel,
                args,
                "shares its bus with another",
            )?;
            let mut short = described(&root, plain)?;
            if let crate::ports::Content::Bytes(bytes) = &mut short.content {
                bytes.truncate(bytes.len() - 1);
            }
            let initramfs = initramfs::build(None, &natives, None, &[short])?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_description_stops(
                arch,
                &image,
                &kernel,
                args,
                "the description is malformed",
            )?;
        }
        // Each first process dying at its start (BA.8, L.object.326, 328): an image
        // that ends at once, under that process's name.
        let dies = native::build_one(arch, args.release, &target, &native::CRASH_AT_START)?;
        for victim in ["devmgr", "partmgr"] {
            let mut dying = natives.clone();
            dying
                .iter_mut()
                .find(|built| built.name == victim)
                .ok_or_else(|| Error::new(format!("no {victim} to replace")))?
                .bytes
                .clone_from(&dies.bytes);
            let initramfs = initramfs::build(None, &dying, None, &carried)?;
            let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
            qemu::test_first_process_dies(arch, &image, &kernel, args, victim)?;
        }
    }
    Ok(())
}

/// The service `test-services` boots: two units of the app `probe`, `front` handed an
/// image and a public data file and linked to `back` by a channel, started again twice
/// (NS-4a).
const SERVICE_ROWS: &str = "[[partition]]\nname = \"front\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\n\
app = \"probe\"\nreserve_pages = 256\nlimit_bytes = 16777216\nrestarts = 2\nhanded = [\"sbin/partition-hello\", { path = \"sbin/devmgr\", kind = \"public\" }]\n\n\
[[partition]]\nname = \"back\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\napp = \"probe\"\n\
reserve_pages = 256\nlimit_bytes = 16777216\nrestarts = 2\n\n\
[[link]]\nfrom = \"front\"\nto = \"back\"\nkind = \"channel\"\nname = \"peer\"\n";

/// The front's network link under `--net`: TCP 7 and the range 61,000-61,099.
const NET_LINK: &str = "\n[[link]]\nfrom = \"front\"\nkind = \"net\"\nname = \"net\"\ntcp = [7]\n\
ranges = [{ protocol = \"tcp\", first = 61000, last = 61099 }]\n";

/// `--net`'s verdict (NATIVE-SERVICES-NET.md §2, L.object.396-398): the kernel made the
/// unit's pair and held its declaration to be its own, reserved its ports for `linuxd`,
/// `netd` took the declaration as the kernel's, and the front held its network end at each
/// start, the one end kept across them.
fn judge_net(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let mut missing: Vec<String> = Vec::new();
    let mut wanted = vec![
        "partmgr  1 units' network pairs made, each declaration the kernel's; 2 ports and ranges reserved for linuxd".to_owned(),
        "netd     unit 0 (row 1) declared by the kernel: 1 TCP, 0 UDP, 1 ranges".to_owned(),
        "linuxd   2 ports and ranges reserved for native services".to_owned(),
    ];
    wanted.extend(
        (0..STARTS)
            .map(|start| format!("service-probe  front start {start}: holds its network end")),
    );
    for want in wanted {
        if !lines.iter().any(|line| line.contains(&want)) {
            missing.push(want);
        }
    }
    if missing.is_empty() {
        println!("{arch}: test-services --net: the unit's pair, its declaration and its kept end");
        return Ok(());
    }
    let verdict = format!(
        "{arch}: test-services --net: missing {}",
        missing.join("; ")
    );
    println!("{verdict}");
    Err(Error::new(verdict))
}

/// Starts of the service the row sees: the first and its two restarts.
const STARTS: u32 = 3;

/// `cargo xtask test-services --kernel-profile max`: a native service's rows
/// (`docs/microkernel/NATIVE-SERVICES.md` §11.1, NS-4a; ledger 11563 D4, 11581 R1).
fn test_services(args: &Args) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-services is for a personality=user profile: --kernel-profile max",
        ));
    }
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 2048;
    }
    // With `--net`, the front has a network link (NATIVE-SERVICES-NET.md §2, NS-6a): the
    // image carries `netd`, which takes the kernel's declaration.
    let net = args.net;
    if net {
        // SAFETY: xtask is one thread here, before any build that reads it.
        unsafe { std::env::set_var("FERRIX_TEST_NETD", "1") };
    }
    for arch in args.arches()? {
        let loader = cargo::build_loader(arch, args.release)?;
        let kernel = cargo::build_kernel(arch, args.release)?;
        let target = paths::target_dir();
        let mut natives = native::build(arch, args.release)?;
        for program in [&native::PARTITION_HELLO, &native::SERVICE_PROBE] {
            natives.push(native::build_one(arch, args.release, &target, program)?);
        }
        let root = target.join("services");
        let image_dir = root.join("sbin");
        std::fs::create_dir_all(&image_dir).map_err(|e| Error::new(e.to_string()))?;
        for name in ["partition-hello", "service-probe", "btrfsd", "devmgr"] {
            if let Some(built) = natives.iter().find(|built| built.name == name) {
                std::fs::write(image_dir.join(name), &built.bytes)
                    .map_err(|e| Error::new(e.to_string()))?;
            }
        }
        // Under `fs=server` the file server's row first, as every such image has it.
        let server = if flags.value("fs") == Some("server") {
            "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n"
        } else {
            ""
        };
        let link = if net { NET_LINK } else { "" };
        let carried = [described(&root, &format!("{server}{SERVICE_ROWS}{link}"))?];
        let initramfs = initramfs::build(None, &natives, None, &carried)?;
        let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
        // Judged in the hook, on every line to here, so that the verdict on the service is
        // given whatever the boot's own checks say after it.
        let _lines = qemu::watch_then(
            arch,
            &image,
            &kernel,
            &args,
            "service probe stays down",
            |watching| {
                watching.read_what_was_said(std::time::Duration::from_secs(1))?;
                // `netd` and `linuxd` start after the manager's READY: their lines later.
                if net {
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
                    let _ = watching.read_more(until, |after| {
                        let said = |text: &str| after.iter().any(|line| line.contains(text));
                        said("netd     unit 0") && said("reserved for native services")
                    })?;
                }
                let lines: Vec<String> = watching
                    .lines()
                    .iter()
                    .chain(watching.after())
                    .cloned()
                    .collect();
                judge_services(arch, &lines, net)?;
                if net {
                    judge_net(arch, &lines)?;
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}

/// The row's verdict on its lines: every start's units each holding the SERVICE row, the
/// front answered on a channel of its own start and its one VMO mapped twice sharing pages, each restart after every job of the last
/// ended and none of an earlier start heard from after a later one began (11581 R1), and
/// the service down once its restarts are spent.
fn judge_services(arch: paths::Arch, lines: &[String], net: bool) -> Result<()> {
    // The front's channels: its link to the back, and with `--net` its network end.
    let channels = 1 + usize::from(net);
    let at = |wanted: &str| lines.iter().position(|line| line.contains(wanted));
    let mut missing: Vec<String> = Vec::new();
    for start in 0..STARTS {
        for wanted in [
            format!(
                "service-probe  front start {start}: holds its job, the log alone, 2 sealed images and {channels} channels: the SERVICE row"
            ),
            format!(
                "service-probe  back start {start}: holds its job, the log alone, 0 sealed images and 1 channels: the SERVICE row"
            ),
            format!(
                "service-probe  front start {start}: answered by start {start}, on a channel of this start"
            ),
            format!("service-probe  front start {start}: one VMO mapped twice shares its pages"),
        ] {
            if at(&wanted).is_none() {
                missing.push(wanted);
            }
        }
    }
    let emptied = lines
        .iter()
        .filter(|line| line.contains("jobs killed and empty before any unit starts again"))
        .count();
    if emptied != STARTS as usize {
        missing.push(format!(
            "{STARTS} services' ends with every job killed and empty, not {emptied}"
        ));
    }
    if at("service probe stays down: no restart left").is_none() {
        missing.push("the service down once its restarts are spent".to_owned());
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.contains("service-probe  FAILED"))
    {
        missing.push(format!("a unit's own check: {}", line.trim()));
    }
    // R1: nothing of an earlier start speaks once a later one has begun.
    for start in 1..STARTS {
        let Some(began) = at(&format!("service-probe  front start {start}: holds")) else {
            continue;
        };
        for earlier in 0..start {
            let heard = format!("service-probe  back start {earlier}: alive");
            if lines.iter().skip(began).any(|line| line.contains(&heard)) {
                missing.push(format!(
                    "R1: back start {earlier} was alive after start {start} began"
                ));
            }
        }
    }
    if let Some(down) = at("service probe stays down")
        && lines
            .iter()
            .skip(down)
            .any(|line| line.contains("service-probe  back start"))
    {
        missing.push("R1: a unit spoke after its service stayed down".to_owned());
    }
    if missing.is_empty() {
        println!(
            "{arch}: test-services: {STARTS} starts of the service, each unit holding its row, each restart clean, then down"
        );
        return Ok(());
    }
    let verdict = format!("{arch}: test-services: {}", missing.join("; "));
    println!("{verdict}");
    Err(Error::new(verdict))
}
