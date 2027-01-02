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
        name: "test-native-std",
        help_at: 1233,
        help: &["test-native-std  Boot std-hello as a native service under --kernel-profile max"],
        run: |_, args| test_native_std(args),
    },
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
            "              at each start, and the whole service ended and started again on a unit's death until it is down",
        ],
        run: |_, args| test_services(args),
    },
    Task {
        name: "test-services-return",
        help_at: 1240,
        help: &[
            "test-services-return  A native service that spent its restarts is started again once their window of five",
            "              minutes is over, and not before, under a personality=user profile (max); it waits for that",
        ],
        run: |_, args| test_services_return(args),
    },
    Task {
        name: "test-services-failed",
        help_at: 1241,
        help: &[
            "test-services-failed  A native service and a partition whose start fails, under a personality=user profile",
            "              (max): each failure is an end, tried again after a second while a restart is left",
        ],
        run: |_, args| test_services_failed(args),
    },
    Task {
        name: "test-services-short",
        help_at: 1242,
        help: &[
            "test-services-short  A native service that ends while another holds all memory, under --kernel-profile max:",
            "              its starts fail, and one succeeds once the memory is back",
        ],
        run: |_, args| test_services_short(args),
    },
    Task {
        name: "test-services-flood",
        help_at: 1224,
        help: &[
            "test-services-flood  A native service floods the debug log under a personality=user profile (max): its row's",
            "              rate holds it, and the kernel's marker line is still in the ring after it (NS-12)",
        ],
        run: |_, args| test_services_flood(args),
    },
    Task {
        name: "test-services-share",
        help_at: 1225,
        help: &[
            "test-services-share  Eight native services at the most rate a row may ask flood the debug log under a",
            "              personality=user profile (max): together they take no more than the services' share (NS-12)",
        ],
        run: |_, args| test_services_share(args),
    },
    Task {
        name: "test-services-manifest",
        help_at: 1226,
        help: &[
            "test-services-manifest  A native service from an app.toml's [service] under a personality=user profile (max):",
            "              the generator's rows, judged against the platform's policy and rendered, boot and hold (NS-5a)",
        ],
        run: |_, args| test_services_manifest(args),
    },
];

/// The file `row` describes, generated and judged against the images and the platform's
/// policy for native services (NS-5a).
pub(crate) fn described(root: &std::path::Path, row: &str) -> Result<crate::ports::File> {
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
        &[
            out_text.as_str(),
            root_text.as_str(),
            "--policy",
            crate::services::POLICY,
        ],
    )?;
    Ok(crate::ports::File {
        path: "etc/ferrix/partitions".to_owned(),
        mode: 0o644,
        content: crate::ports::Content::Bytes(
            std::fs::read(&out).map_err(|e| Error::new(e.to_string()))?,
        ),
    })
}

/// edu, held for a safety partition, where its own root port does not confine
/// it, and where another device's does not: the boot stops.
///
/// Verifies: L.iommu.121
fn held_where_ports_are_open(
    image: &std::path::Path,
    kernel: &cargo::Kernel,
    args: &Args,
) -> Result<()> {
    for (port, why) in [
        (
            qemu::EDU_PORT,
            "a device whose root port does not confine it",
        ),
        (
            qemu::E1000E_PORT,
            "another device below a port that does not confine it",
        ),
    ] {
        let mut open = args.clone();
        open.port_without_acs = Some(port);
        qemu::test_description_stops(paths::Arch::X86_64, image, kernel, &open, why)?;
    }
    Ok(())
}

/// The description's name as the archive has it, its terminator with it.
const DESCRIPTION_NAME: &[u8] = b"etc/ferrix/partitions\0";
/// The bytes of a `newc` header, which a file's name follows.
const CPIO_HEADER: usize = 110;

/// The same of [`initramfs::NATIVE_END`].
const WITNESS_NAME: &[u8] = b"sbin/.native-end\0";

/// What of an archive is damaged, one byte each.
#[derive(Clone, Copy)]
enum Damage {
    /// The magic of the description's header: the archive no longer reads whole.
    Header,
    /// The last letter of its name: the archive reads whole, and has no description.
    Name,
    /// What the builder says of it, in an image that has one.
    Witness,
}

/// Damage the archive inside `image`.
fn damage(image: &std::path::Path, what: Damage) -> Result<()> {
    let at = |why: &str| Error::new(format!("{}: {why}", image.display()));
    let mut bytes = std::fs::read(image).map_err(|e| at(&e.to_string()))?;
    let name = match what {
        Damage::Header | Damage::Name => DESCRIPTION_NAME,
        Damage::Witness => WITNESS_NAME,
    };
    let entry = bytes
        .windows(CPIO_HEADER + name.len())
        .position(|entry| entry.starts_with(b"070701") && entry.ends_with(name))
        .ok_or_else(|| at("nothing of that name in its archive to damage"))?;
    let named = entry + CPIO_HEADER + name.len();
    let (place, byte) = match what {
        Damage::Header => (entry, b'X'),
        Damage::Name => (named - 2, b'z'),
        Damage::Witness => (entry + (named - entry).next_multiple_of(4), b'n'),
    };
    if let Some(slot) = bytes.get_mut(place) {
        *slot = byte;
    }
    std::fs::write(image, bytes).map_err(|e| at(&e.to_string()))
}

/// The images with no description, with no manager, and with another program in a first
/// process's place.
fn without_a_description_or_an_answer(
    arch: paths::Arch,
    args: &Args,
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
    natives: &[native::Built],
    carried: &[crate::ports::File],
) -> Result<()> {
    // An image with no description: the manager is started all the same, told so, and
    // has nothing to start (docs/microkernel/FIRST-PROCESS.md §5, step 1).
    let initramfs = initramfs::build(None, natives, None, &[])?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    qemu::test_no_description(arch, &image, kernel, args)?;
    // And with no manager in it, it stops by name.
    let unmanaged: Vec<_> = natives
        .iter()
        .filter(|built| built.name != "partmgr")
        .cloned()
        .collect();
    let initramfs = initramfs::build(None, &unmanaged, None, &[])?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    let why = "the manager's image is not in the archive";
    qemu::test_description_stops(arch, &image, kernel, args, why)?;
    // An archive damaged at its description's header, every program before it whole: it
    // must not read as an image with no description (L.object.437).
    // Damaged in the finished image, since the builder refuses such an archive.
    let initramfs = initramfs::build(None, natives, None, carried)?;
    let not_as_built = "the image's description is not as its builder says";
    for (what, why) in [
        (Damage::Header, "the startup archive is damaged"),
        (Damage::Name, not_as_built),
        (Damage::Witness, not_as_built),
    ] {
        let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
        damage(&image, what)?;
        qemu::test_description_stops(arch, &image, kernel, args, why)?;
    }
    // A manager that asks for what it needs as it may not (L.object.448), and for partitions
    // (L.object.439).
    // The last in an image whose description has a partition, which that manager never asks
    // for: needing nothing is no fault, so the boot goes on to where it asks badly.
    let none: &[crate::ports::File] = &[];
    let asking = native::NEEDS.into_iter().chain(native::ASKS);
    let asking = asking.map(|(program, why)| (program, why, none));
    for (program, why, carried) in
        asking.chain([(native::ASKS_BADLY.0, native::ASKS_BADLY.1, carried)])
    {
        let by = native::build_one(arch, args.release, &paths::target_dir(), &program)?;
        let mut replaced = natives.to_vec();
        let manager = replaced.iter_mut().find(|built| built.name == "partmgr");
        manager
            .ok_or_else(|| Error::new("no partmgr to replace"))?
            .bytes
            .clone_from(&by.bytes);
        let initramfs = initramfs::build(None, &replaced, None, carried)?;
        let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
        qemu::test_description_stops(arch, &image, kernel, args, why)?;
    }
    // And for a `devmgr` the kernel cannot start: said, each in its own line, and the boot
    // goes on (L.object.446).
    for (program, line) in native::ASKS_DEVMGR {
        let by = native::build_one(arch, args.release, &paths::target_dir(), &program)?;
        let mut replaced = natives.to_vec();
        let manager = replaced.iter_mut().find(|built| built.name == "partmgr");
        manager
            .ok_or_else(|| Error::new("no partmgr to replace"))?
            .bytes
            .clone_from(&by.bytes);
        let initramfs = initramfs::build(None, &replaced, None, &[])?;
        let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
        qemu::test_goes_on_without_devmgr(arch, &image, kernel, args, line)?;
    }
    // Each first process dying at its start (BA.8, L.object.326, 328), and a manager
    // that never says READY: another image under that process's name. The manager's
    // with a description and with none.
    let dies = native::build_one(
        arch,
        args.release,
        &paths::target_dir(),
        &native::CRASH_AT_START,
    )?;
    let silent = native::build_one(
        arch,
        args.release,
        &paths::target_dir(),
        &native::SILENT_AT_START,
    )?;
    for (victim, by, described) in [
        ("devmgr", &dies, true),
        ("partmgr", &dies, true),
        ("partmgr", &dies, false),
        ("partmgr", &silent, true),
        ("partmgr", &silent, false),
    ] {
        let mut replaced = natives.to_vec();
        replaced
            .iter_mut()
            .find(|built| built.name == victim)
            .ok_or_else(|| Error::new(format!("no {victim} to replace")))?
            .bytes
            .clone_from(&by.bytes);
        let carried = if described { carried } else { &[] };
        let initramfs = initramfs::build(None, &replaced, None, carried)?;
        let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
        if by.name == silent.name {
            let why = "the manager said nothing in time";
            qemu::test_description_stops(arch, &image, kernel, args, why)?;
        } else {
            qemu::test_first_process_dies(arch, &image, kernel, args, victim)?;
        }
    }
    Ok(())
}

/// Write `byte` at `at`, a place the caller's file has.
fn put(bytes: &mut [u8], at: usize, byte: u8) {
    if let Some(slot) = bytes.get_mut(at) {
        *slot = byte;
    }
}

/// The bytes of `file`, changed by `change`.
fn with(
    mut file: crate::ports::File,
    change: impl FnOnce(&mut Vec<u8>),
) -> Vec<crate::ports::File> {
    if let crate::ports::Content::Bytes(bytes) = &mut file.content {
        change(bytes);
    }
    vec![file]
}

/// Descriptions the builder's checks refuse, each made by changing a good one's bytes. What is
/// wrong in the header or the device table the kernel stops at (L.object.323, 447); what is
/// wrong behind them the manager says and ends at, which stops the machine (L.object.326).
fn the_description_stops(
    arch: paths::Arch,
    args: &Args,
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
    natives: &[native::Built],
    root: &std::path::Path,
) -> Result<()> {
    use ferrix_partition_desc::{DEVICE_BYTES, HEADER_BYTES};
    let plain = "[[partition]]\nname = \"hello\"\nimage = \"sbin/partition-hello\"\n";
    let one = described(root, plain)?;
    let held = described(
        root,
        &format!(
            "{plain}[[partition.devices]]\nkind = \"pci\"\nbdf = 512\nvendor = 4660\ndevice = 4584\n"
        ),
    )?;
    let malformed = "the description is malformed";
    for (carried, why) in [
        (with(one.clone(), |bytes| put(bytes, 4, 3)), malformed),
        (
            with(one.clone(), |bytes| bytes.truncate(HEADER_BYTES - 1)),
            malformed,
        ),
        (with(held.clone(), |bytes| put(bytes, 18, 62)), malformed),
        (
            with(held, |bytes| {
                let device = bytes.get(HEADER_BYTES..HEADER_BYTES + DEVICE_BYTES);
                let device = device.unwrap_or_default().to_vec();
                let _ = bytes.splice(HEADER_BYTES..HEADER_BYTES, device).count();
                put(bytes, 18, 2);
                put(bytes, HEADER_BYTES + 2 * DEVICE_BYTES + 156, 2);
            }),
            "a device is listed twice",
        ),
        (
            with(one.clone(), |bytes| put(bytes, HEADER_BYTES + 160, 9)),
            "the description is malformed: Role",
        ),
        (
            with(one, |bytes| bytes.truncate(bytes.len() - 1)),
            "the description is malformed: Length",
        ),
    ] {
        let initramfs = initramfs::build(None, natives, None, &carried)?;
        let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
        qemu::test_description_stops(arch, &image, kernel, args, why)?;
    }
    Ok(())
}

/// A file server asked for where the description lists a safety device, whose disks it would be
/// given besides: the kernel's stop, whatever the manager thinks of it (BTRFSD.md, BD.3).
/// For a kernel with no file system of its own.
pub(crate) fn a_server_beside_a_safety_device(
    arch: paths::Arch,
    args: &Args,
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
    natives: &[native::Built],
) -> Result<()> {
    let root = paths::target_dir().join("server-beside");
    crate::services::write_under(&root, "sbin/partition-hello", b"no one starts it")?;
    let held = described(
        &root,
        "[[partition]]\nname = \"hello\"\nimage = \"sbin/partition-hello\"\n\
         [[partition.devices]]\nkind = \"pci\"\nbdf = 512\nvendor = 4660\ndevice = 4584\n",
    )?;
    let by = native::build_one(
        arch,
        args.release,
        &paths::target_dir(),
        &native::NEEDS_A_SERVER,
    )?;
    let mut replaced = natives.to_vec();
    let manager = replaced.iter_mut().find(|built| built.name == "partmgr");
    manager
        .ok_or_else(|| Error::new("no partmgr to replace"))?
        .bytes
        .clone_from(&by.bytes);
    let initramfs = initramfs::build(None, &replaced, None, &[held])?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    let why = "a file server beside a safety device";
    qemu::test_description_stops(arch, &image, kernel, args, why)
}

/// The machine's own partition as its row says (L.object.445): another image than the
/// default's and a figure of memory; and one that is not in the archive, which stops the boot.
fn the_machine_by_its_row(
    arch: paths::Arch,
    args: &Args,
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
    natives: &[native::Built],
) -> Result<()> {
    const PATH: &str = "sbin/own";
    /// 192 MiB.
    const FRAMES: u64 = 49_152;
    let linuxd = natives
        .iter()
        .find(|built| built.name == "linuxd")
        .ok_or_else(|| Error::new("linuxd was not built"))?;
    let root = paths::target_dir().join("machine-row");
    crate::services::write_under(&root, PATH, &linuxd.bytes)?;
    let row = crate::services::MACHINE_ROW
        .replace("sbin/linuxd", PATH)
        .replace("reserve_pages = 0", &format!("reserve_pages = {FRAMES}"));
    let description = described(&root, &row)?;
    let own = crate::ports::File {
        path: PATH.to_owned(),
        mode: 0o755,
        content: crate::ports::Content::Bytes(linuxd.bytes.clone()),
    };
    let initramfs = initramfs::build(None, natives, None, &[description.clone(), own])?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    qemu::test_machine_by_its_row(arch, &image, kernel, args, (PATH, FRAMES))?;
    // The checker refuses such a row, so the image is made without the file.
    let initramfs = initramfs::build(None, natives, None, &[description])?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    qemu::test_description_stops(arch, &image, kernel, args, "no such image")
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
        the_machine_by_its_row(arch, args, (&loader, &kernel), &natives)?;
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
            held_where_ports_are_open(&image, &kernel, args)?;
            // A device that asks for a certified driver: the description adds the flag, the
            // checker lets it by, and the manager holds a node held to K14's grant (ledger
            // 6564 Y.1, reversed at 6803 (iv)).
            let mut needs = described(&root, &device(0x0200))?;
            if let crate::ports::Content::Bytes(bytes) = &mut needs.content
                && let Some(flag) = bytes.get_mut(ferrix_partition_desc::HEADER_BYTES + 4)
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
            the_description_stops(arch, args, (&loader, &kernel), &natives, &root)?;
        }
        without_a_description_or_an_answer(arch, args, (&loader, &kernel), &natives, &carried)?;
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
[[link]]\nfrom = \"front\"\nto = \"back\"\nkind = \"channel\"\nname = \"peer\"\n\n\
[[link]]\nfrom = \"back\"\nkind = \"log\"\nname = \"kernel-log\"\n";

/// The row's verdict, given in the watch's hook on every line to there (and, with
/// `--net`, after the unit is up and the host's TCP 7 was answered), so that it is given
/// whatever the boot's own checks say after it.
fn judge_in_hook(
    watching: &mut qemu::Watching<'_>,
    (arch, row): (paths::Arch, &str),
    (echo_port, settle): (Option<u16>, std::time::Duration),
    judge: fn(paths::Arch, &[String]) -> Result<()>,
) -> Result<()> {
    if row == FAILED_ROW {
        tries_apart(watching, arch)?;
    }
    let net = echo_port.is_some();
    watching.read_what_was_said(settle)?;
    // `netd` and `linuxd` start after the manager's READY: their lines later.
    let mut answer = String::new();
    if let Some(host) = echo_port {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(90);
        let _ = watching.read_more(until, |after| {
            let said = |text: &str| after.iter().any(|line| line.contains(text));
            said("service-echo  up at") && said("reserved for native services")
        })?;
        answer = echo_through(host);
        println!("  {arch}: the host's TCP 7, through the gateway: {answer}");
        // The unit's first start then plants its spoofs and ends; its second start takes a
        // fresh ring (NET.8), and the Linux side has tried to bind the unit's ports (NET.6).
        let until = std::time::Instant::now() + std::time::Duration::from_secs(90);
        let _ = watching.read_more(until, |after| {
            let count = |text: &str| after.iter().filter(|line| line.contains(text)).count();
            count("service-echo  up at") >= 2 && count("net-row: probe status") >= 1
        })?;
        let again = echo_through(host);
        println!("  {arch}: the host's TCP 7 after the unit's restart: {again}");
        if again != answer {
            answer = format!("{answer}, then after the restart {again}");
        }
        watching.read_what_was_said(std::time::Duration::from_secs(2))?;
    }
    let lines: Vec<String> = watching
        .lines()
        .iter()
        .chain(watching.after())
        .cloned()
        .collect();
    // Both verdicts said, whichever fails: a row's every finding in one run.
    let services = judge(arch, &lines);
    let network = if net {
        judge_net(arch, &lines, &answer)
    } else {
        Ok(())
    };
    services.and(network)
}

/// NET.5's kernel half (L.object.399): a declared port inside `linuxd`'s ephemeral range,
/// planted in the built bytes past the generator and the checker, stops the boot as a
/// malformed description.
fn planted_overlap(
    arch: paths::Arch,
    args: &Args,
    root: &std::path::Path,
    rows: &str,
    (natives, more): (&[native::Built], Vec<crate::ports::File>),
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
) -> Result<()> {
    let mut planted = described(root, rows)?;
    if let crate::ports::Content::Bytes(bytes) = &mut planted.content {
        let at = bytes.len() - 256 + 44;
        if let Some(port) = bytes.get_mut(at..at + 2) {
            port.copy_from_slice(&33_000_u16.to_le_bytes());
        }
    }
    let mut bad = vec![planted];
    bad.extend(more);
    let initramfs = initramfs::build(None, natives, None, &bad)?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    qemu::test_description_stops(arch, &image, kernel, args, "the description is malformed")?;
    println!("{arch}: test-services --net: a declared port in linuxd's range stops the boot");
    Ok(())
}

/// The service `--net` adds: one unit of app `echo`, with a network link declaring TCP 7
/// and the range 61,000-61,099 (NATIVE-SERVICES-NET.md §7).
const ECHO_ROWS: &str = "\n[[partition]]\nname = \"echo\"\nimage = \"sbin/service-echo\"\nrole = \"service\"\n\
app = \"echo\"\nreserve_pages = 1024\nlimit_bytes = 33554432\nrestarts = 1\n\n\
[[link]]\nfrom = \"echo\"\nkind = \"net\"\nname = \"net\"\ntcp = [7]\n\
ranges = [{ protocol = \"tcp\", first = 61000, last = 61099 }]\n";

/// The Linux side's script under `--net`: its interface up and its DHCP client running,
/// without `-q`, so that it holds and renews the machine's one lease.
const NET_SCRIPT: &str = "ip link set eth0 up\ndhcpc -i eth0 -t 5 -T 2 &\nsleep 5\n\
timeout 2 nc -l -p 7; echo \"net-row: bind 7 status $?\"\n\
timeout 2 nc -l -p 61050; echo \"net-row: bind 61050 status $?\"\n\
/bin/netprobe; echo \"net-row: probe status $?\"\nsleep 600\nexit 9\n";

/// What the guest's TCP 7 answers, through the gateway's forward at `host`.
fn echo_through(host: u16) -> String {
    use std::io::{Read, Write};
    let sent = b"ferrix native service echo\n";
    let connected = std::net::TcpStream::connect(("127.0.0.1", host));
    let Ok(mut stream) = connected else {
        return "no connection".to_owned();
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    if stream.write_all(sent).is_err() {
        return "the request was not taken".to_owned();
    }
    let mut got = vec![0_u8; sent.len()];
    match stream.read_exact(&mut got) {
        Ok(()) if got == sent => "the same bytes back".to_owned(),
        Ok(()) => format!("other bytes: {:?}", String::from_utf8_lossy(&got)),
        Err(e) => format!("no answer: {e}"),
    }
}

/// `--net`'s verdict (NATIVE-SERVICES-NET.md §2, L.object.396-398): the manager
/// reserved the unit's ports for `linuxd`, the kernel made its pair and wrote its declaration,
/// `netd` took the declaration as the kernel's, and the front held its network end at each
/// start, the one end kept across them.
fn judge_net(arch: paths::Arch, lines: &[String], answer: &str) -> Result<()> {
    let mut missing: Vec<String> = Vec::new();
    if answer != "the same bytes back" {
        missing.push(format!("the host's TCP 7 answered by the unit ({answer})"));
    }
    let wanted = [
        "partmgr  2 ports and ranges reserved for linuxd",
        "netd     unit 0 (row 3) declared: 1 TCP, 0 UDP, 1 ranges",
        "linuxd   2 ports and ranges reserved for native services",
        "netd     unit 0 started: a fresh ring",
        "service-echo  up at 10.0.2.15/24",
        "service-echo  echoed",
        // NET.6: the Linux side refused the unit's port and a port of its range.
        "net-row: bind 7 status 1",
        "net-row: bind 61050 status 1",
        // NET.1-NET.3: each planted frame dropped by netd.
        "unit 0's frame dropped: SourceMac",
        "unit 0's frame dropped: SourceAddress",
        "unit 0's frame dropped: Arp",
        "unit 0's frame dropped: Port",
        // The IPv6 one: the row's network gives the machine no IPv6 address.
        "unit 0's frame dropped: NoLease",
        // §7 step 5, NET.3's fourth rule: a raw segment from the unit's port, dropped from
        // eth0; step 2's ports are held below.
        "net-row: raw from TCP 7 sent: 20 bytes",
        "netd     eth0's frame dropped: UnitsPort",
        "net-row: probe status 0",
        // NET.4: the unit's own declaration after the kernel's refused.
        "service-echo  its own declaration of TCP 8 sent: true",
        "netd     unit 0's message refused: DeclaredAgain",
    ]
    .map(str::to_owned);
    // §7 step 2: the Linux side's own connections take ports in its ephemeral range.
    for protocol in ["udp", "tcp"] {
        let said = format!("net-row: outbound {protocol} port ");
        let port = lines.iter().find_map(|line| {
            line.split_once(&said)
                .and_then(|(_, rest)| rest.trim().parse::<u16>().ok())
        });
        match port {
            Some(port) if (32_768..=60_999).contains(&port) => {}
            Some(port) => missing.push(format!(
                "{protocol} outbound port {port} outside 32768-60999"
            )),
            None => missing.push(format!("lacks `{said}N`")),
        }
    }
    // NET.8: the unit's second start took a fresh ring, and was served from it.
    for (text, most) in [
        ("netd     unit 0 started: a fresh ring", 2),
        ("service-echo  up at", 2),
    ] {
        let seen = lines.iter().filter(|line| line.contains(text)).count();
        if seen < most {
            missing.push(format!("{text} {most} times, not {seen}"));
        }
    }
    for want in wanted {
        // A status is the line's end: `status 1` is not `status 143`.
        let seen = if want.starts_with("net-row:") {
            lines.iter().any(|line| line.trim_end().ends_with(&want))
        } else {
            lines.iter().any(|line| line.contains(&want))
        };
        if !seen {
            missing.push(format!("lacks `{want}`"));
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

/// `--net`'s Linux side: the kernel with ferrousli's busybox as init running
/// [`NET_SCRIPT`], and what the archive carries for it: busybox's applets, `nc` and
/// `timeout` for its attempts on the unit's ports (NET.6), and the DHCP client.
fn net_side(arch: paths::Arch, args: &Args) -> Result<(cargo::Kernel, Vec<crate::ports::File>)> {
    let busybox = crate::program_for(args.init.as_deref().unwrap_or("ferrousli"), arch)?;
    let mut more = crate::shell::netd_carried(&busybox)?;
    let bytes = std::fs::read(&busybox).map_err(|e| Error::new(e.to_string()))?;
    more.extend(["bin/nc", "bin/timeout"].map(|path| crate::ports::File {
        path: path.to_owned(),
        mode: 0o755,
        content: crate::ports::Content::Bytes(bytes.clone()),
    }));
    more.extend(crate::dhcp::carried(arch)?);
    // §7 steps 2 and 5: the Linux side's own ports, and a raw segment from the unit's.
    let probe = crate::sem::build_test("netprobe", arch, None, false)?;
    more.push(crate::ports::File {
        path: "bin/netprobe".to_owned(),
        mode: 0o755,
        content: crate::ports::Content::Bytes(
            std::fs::read(&probe).map_err(|e| Error::new(e.to_string()))?,
        ),
    });
    let kernel = cargo::build_kernel_with_init(arch, args.release, &busybox, NET_SCRIPT)?;
    Ok((kernel, more))
}

/// Starts of the service the row sees: the first and its two restarts.
const STARTS: u32 = 3;

/// `cargo xtask test-services --kernel-profile max`: a native service's rows
/// (`docs/microkernel/NATIVE-SERVICES.md` §11.1, NS-4a; ledger 11563 D4, 11581 R1), with
/// `--net` a unit's network pair (NATIVE-SERVICES-NET.md §7, NS-6a), and the wall clock a
/// unit reads (§8, NS-11a).
///
/// Verifies: L.object.396, L.object.397, L.object.413
/// For the manager's L.object.390, L.object.398, L.object.399 (docs/microkernel/BOOT-AUTHORITY.md section 7).
/// Verifies: H.SCHED.32, L.object.420, L.object.421
/// Verifies: L.object.435
/// For the manager's L.object.436 (docs/microkernel/BOOT-AUTHORITY.md section 7).
fn test_services(args: &Args) -> Result<()> {
    boot_services(
        args,
        "test-services",
        SERVICE_ROWS,
        "service probe is down",
        std::time::Duration::from_secs(1),
        judge_services,
    )
}

/// The time the manager counts a service's restarts in, in seconds (`partmgr`'s `WINDOW`).
const WINDOW: u64 = 300;

/// The Linux side of the rows that wait: it only keeps the machine up, past the longest window
/// and past the row's own timeout, so that no return is the row's failure and not a power-off.
const RETURN_SCRIPT: &str = "sleep 1200\nexit 9\n";

/// `cargo xtask test-services-return --kernel-profile max`: the service of `test-services`,
/// watched past the time it is down: it is started again when the window its restarts were
/// counted in is over, by the guest's own clock, and nothing of it runs in between
/// (L.object.393). The wait is the product's own, so the row takes as long; the machine is
/// idle for it.
fn test_services_return(args: &Args) -> Result<()> {
    let mut args = args.clone();
    args.timeout = args.timeout.max(WINDOW + 120);
    boot_services(
        &args,
        RETURN_ROW,
        SERVICE_ROWS,
        &format!("service-probe  front start {STARTS}: answered by start {STARTS}"),
        std::time::Duration::from_secs(1),
        judge_return,
    )
}

/// The row that waits for the service to come back.
const RETURN_ROW: &str = "test-services-return";

/// The monotonic time of the front's start `start`, in nanoseconds, from its clock line.
fn began_at(lines: &[String], start: u32) -> Option<u64> {
    let wanted = format!("service-probe  front start {start}: wall clock ");
    let line = lines.iter().find(|line| line.contains(&wanted))?;
    Some(number_after(line, "between monotonic ")).filter(|&nanos| nanos != u64::MAX)
}

/// The return's verdict: down with its restarts spent and the time said, then started again
/// when the window is over, with no line of a unit of it in between. The window begins at
/// the first restart, and both times are the units' own.
fn judge_return(arch: paths::Arch, lines: &[String]) -> Result<()> {
    /// What a start takes to come to its clock line, and more, in milliseconds.
    const SLACK: u64 = 5_000;
    let at = |wanted: &str| lines.iter().position(|line| line.contains(wanted));
    let mut missing: Vec<String> = Vec::new();
    let down = at("service probe is down: no restart left; started again in ");
    let back = at("service probe: its restarts are its own again; starting it");
    match (down, back) {
        (Some(down), Some(back)) if down < back => {
            let line = lines.get(down).map_or("", String::as_str);
            let wait = number_after(line, "started again in ");
            if !(WINDOW - 30..=WINDOW).contains(&wait) {
                missing.push(format!("down for the rest of {WINDOW} s, not for {wait}"));
            }
            if lines
                .iter()
                .take(back)
                .skip(down)
                .any(|line| line.contains("service-probe  "))
            {
                missing.push("a unit spoke while its service was down".to_owned());
            }
        }
        _ => missing.push("the service down, its time said, and then started again".to_owned()),
    }
    match (began_at(lines, 1), began_at(lines, STARTS)) {
        (Some(first), Some(again)) => {
            let apart = again.saturating_sub(first) / 1_000_000;
            let window = WINDOW * 1_000;
            if !(window - SLACK..=window + SLACK).contains(&apart) {
                missing.push(format!(
                    "started again {window} ms after the first restart, not {apart}"
                ));
            }
        }
        _ => missing.push("the clock lines of the first restart and of the return".to_owned()),
    }
    verdict(
        arch,
        RETURN_ROW,
        &missing,
        "a service with its restarts spent is down for their window, and is then started again",
    )
}

/// The row whose starts fail, and the rows of it whose images are not the description's.
const FAILED_ROW: &str = "test-services-failed";
const NOT_GENUINE: [&str; 2] = ["hello", "back"];

/// [`SERVICE_ROWS`] with a partition of one restart before them.
fn failed_rows() -> String {
    format!(
        "[[partition]]\nname = \"hello\"\nimage = \"sbin/partition-hello\"\nrestarts = 1\n\n{SERVICE_ROWS}"
    )
}

/// [`described`], and for [`FAILED_ROW`] the digests of [`NOT_GENUINE`] planted after the
/// checker has passed it.
fn described_for(row: &str, root: &std::path::Path, rows: &str) -> Result<crate::ports::File> {
    let mut description = described(root, rows)?;
    if row == FAILED_ROW {
        plant_digests(&mut description, &NOT_GENUINE)?;
    }
    Ok(description)
}

/// Make the digest of each row of `names` another image's in a description the checker has
/// passed, as no build would: what the manager then refuses to start it refuses each time.
fn plant_digests(description: &mut crate::ports::File, names: &[&str]) -> Result<()> {
    let crate::ports::Content::Bytes(bytes) = &mut description.content else {
        return Err(Error::new("a description that is no bytes"));
    };
    for name in names {
        let mut padded = [0_u8; 32];
        for (slot, byte) in padded.iter_mut().zip(name.bytes()) {
            *slot = byte;
        }
        let digest = bytes
            .windows(32)
            .position(|window| window == padded)
            .and_then(|at| bytes.get_mut(at + 32))
            .ok_or_else(|| Error::new(format!("no row {name} in the description")))?;
        *digest ^= 0xFF;
    }
    Ok(())
}

/// `cargo xtask test-services-failed --kernel-profile max`: a unit, and a plain partition,
/// whose start fails each time. Each failure counts once as an end by the rows' rule
/// (L.object.393), the unit that did start is ended with it, and the next start comes after
/// a pause.
fn test_services_failed(args: &Args) -> Result<()> {
    boot_services(
        args,
        FAILED_ROW,
        &failed_rows(),
        FIRST_FAILURE,
        std::time::Duration::from_secs(1),
        judge_failed,
    )
}

/// The first failed start of the service, where [`tries_apart`] begins to count; the
/// partition's is just before it.
const FIRST_FAILURE: &str = "service probe: a start of it failed";

/// The tries after the first failure, each timed as its line comes: the service's second and
/// third and the partition's second are a second after the one before. A line can come late
/// on a busy host and not early, so less than 0.8 s is too soon, and the upper bound is wide.
fn tries_apart(watching: &mut qemu::Watching<'_>, arch: paths::Arch) -> Result<()> {
    use std::time::{Duration, Instant};
    let first = Instant::now();
    let (mut service, mut partition): (Vec<Instant>, Vec<Instant>) = (vec![first], vec![first]);
    let _ = watching.read_more(first + Duration::from_secs(20), |after| {
        for (times, wanted) in [
            (&mut service, FIRST_FAILURE),
            (&mut partition, "hello not started: "),
        ] {
            let seen = after.iter().filter(|line| line.contains(wanted)).count();
            while times.len() <= seen {
                times.push(Instant::now());
            }
        }
        after
            .iter()
            .any(|line| line.contains("service probe is down"))
    })?;
    let mut missing: Vec<String> = Vec::new();
    for (who, times, tries) in [("service", &service, 3), ("partition", &partition, 2)] {
        let apart: Vec<u128> = times
            .windows(2)
            .filter_map(|pair| match pair {
                [before, after] => Some(after.duration_since(*before).as_millis()),
                _ => None,
            })
            .collect();
        println!("  {arch}: the {who}'s tries, in ms after the one before: {apart:?}");
        if times.len() != tries || apart.iter().any(|ms| !(800..5_000).contains(ms)) {
            missing.push(format!(
                "the {who}'s {tries} tries a second apart, not {apart:?} ms"
            ));
        }
    }
    verdict(
        arch,
        FAILED_ROW,
        &missing,
        "each try came a second after the last",
    )
}

/// The failed starts' verdict: as many as the rule allows and no more, each said once.
fn judge_failed(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let mut missing: Vec<String> = Vec::new();
    for (wanted, times) in [
        ("service unit front started", STARTS as usize),
        (
            "service unit back not started: its image's digest is not the description's",
            STARTS as usize,
        ),
        (
            "service probe: a start of it failed; ending the service",
            STARTS as usize,
        ),
        (
            "service probe: starting it again in 1000 ms, 1 restarts left",
            1,
        ),
        (
            "service probe: starting it again in 1000 ms, 0 restarts left",
            1,
        ),
        (
            "service probe is down: no restart left; started again in ",
            1,
        ),
        (
            "service: 1 jobs killed and empty before any unit starts again",
            STARTS as usize,
        ),
        ("service unit back started", 0),
        (
            "hello not started: its image's digest is not the description's",
            2,
        ),
        ("hello: starting it again in 1000 ms, 0 restarts left", 1),
        ("hello stays down: no restart left", 1),
        ("partition-hello  up", 0),
    ] {
        let seen = lines.iter().filter(|line| line.contains(wanted)).count();
        if seen != times {
            missing.push(format!("`{wanted}` {times} times, not {seen}"));
        }
    }
    verdict(
        arch,
        FAILED_ROW,
        &missing,
        "each failed start was one end by the rule, its service ended with it, and the next came after a pause",
    )
}

/// Two services of one unit each: the hog, and one whose start needs more than it leaves,
/// which may be started again eight times: once a second while the memory is held, and some
/// to spare.
const SHORT_ROWS: &str = "[[partition]]\nname = \"hog\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\n\
app = \"hog\"\nreserve_pages = 256\nlimit_bytes = 1073741824\nrestarts = 0\nhanded = [\"sbin/partition-hello\"]\n\n\
[[partition]]\nname = \"heavy\"\nimage = \"sbin/service-heavy\"\nrole = \"service\"\napp = \"heavy\"\n\
reserve_pages = 256\nlimit_bytes = 33554432\nrestarts = 8\n\n\
[[link]]\nfrom = \"heavy\"\nkind = \"log\"\nname = \"kernel-log\"\n";

/// The row whose service is short of memory for a while.
const SHORT_ROW: &str = "test-services-short";

/// `cargo xtask test-services-short --kernel-profile max`: a service ends while another holds
/// the machine's free memory. Its starts fail until the other lets go, and then one succeeds:
/// a shortage that passes takes no service down for good (L.object.393).
fn test_services_short(args: &Args) -> Result<()> {
    boot_services(
        args,
        SHORT_ROW,
        SHORT_ROWS,
        "service-probe  hog: lets go",
        std::time::Duration::from_secs(4),
        judge_short,
    )
}

/// The shortage's verdict: a start failed while the hog held the memory, none was made that
/// did not, and after it let go one came up and stayed.
fn judge_short(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let at = |wanted: &str| lines.iter().position(|line| line.contains(wanted));
    let mut missing: Vec<String> = Vec::new();
    match (
        at("service-heavy  start 0: the memory is held, ending"),
        at("service-probe  hog: lets go"),
    ) {
        (Some(ended), Some(goes)) if ended < goes => {
            let during = lines.get(ended..goes).unwrap_or_default();
            let after = lines.get(goes..).unwrap_or_default();
            let failed = during
                .iter()
                .filter(|line| line.contains("service heavy: a start of it failed"))
                .count();
            if failed == 0 {
                missing.push("a start that failed while the memory was held".to_owned());
            }
            let up = after
                .iter()
                .position(|line| line.contains("service-heavy  start ") && line.contains(": up"));
            let stayed = up.is_some_and(|up| {
                !after
                    .iter()
                    .skip(up)
                    .any(|line| line.contains("service heavy: "))
            });
            if !stayed {
                missing
                    .push("a start that came up once the memory was back, and stayed".to_owned());
            }
        }
        _ => missing.push("the first start's end while the memory was held".to_owned()),
    }
    if let Some(line) = lines.iter().find(|line| line.contains("  FAILED: ")) {
        missing.push(format!("a unit's own check: {}", line.trim()));
    }
    // The file server, each time so far: what holds the memory holds it by handle, which the
    // kill does not count (finding F-173). Said, and not this row's to judge; once it is
    // mended the hog is the one that goes, and the row needs another shortage.
    for line in lines.iter().filter(|line| line.contains("  oom      pid ")) {
        println!("  {arch}: beside it, a kill for memory: {}", line.trim());
    }
    verdict(
        arch,
        SHORT_ROW,
        &missing,
        "starts that failed for want of memory were tried again, and one came up once it was back",
    )
}

/// A service with no files, links or network. Its own entry checks the
/// bootstrap, clock, sleep and collections, then prints through the log.
fn test_native_std(args: &Args) -> Result<()> {
    const ROW: &str = r#"[[partition]]
name = "hello"
image = "sbin/std-hello"
role = "service"
app = "hello"
reserve_pages = 256
limit_bytes = 16777216
restarts = 0
"#;
    const OK: &str = "std-hello: 2 words, bootstrap taken once, elapsed ";
    boot_services(
        args,
        "test-native-std",
        ROW,
        "service hello stays down",
        std::time::Duration::from_secs(1),
        |arch, lines| {
            let successful = lines.iter().any(|line| {
                line.contains(
                    "service hello: unit hello ended: Some(ProcessStatus { state: 1, value: 0 })",
                )
            });
            if !successful || !lines.iter().any(|line| line.contains(OK)) {
                return Err(Error::new(format!(
                    "{arch}: std-hello did not finish its checks"
                )));
            }
            println!("{arch}: test-native-std: the native program passed");
            Ok(())
        },
    )
}

/// The service `test-services-flood` boots: one unit of the app `flood`, no link, its
/// row's debug-log rate the default (NS-12).
const FLOOD_ROWS: &str = "[[partition]]\nname = \"flood\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\n\
app = \"flood\"\nreserve_pages = 256\nlimit_bytes = 16777216\nrestarts = 0\n";

/// The flooding service's rate on the debug log: its row's default, bytes a second.
const FLOOD_RATE: u64 = 1024;

/// `cargo xtask test-services-flood --kernel-profile max`: a service writes to the debug
/// log as fast as it can, and its row's rate holds it while the kernel's own lines stay
/// readable (NS-12, ledger 11576 M1, L.object.404).
///
/// Verifies: H.DEV.16
/// Verifies: L.object.401, L.object.402, L.object.403, L.object.404
fn test_services_flood(args: &Args) -> Result<()> {
    boot_services(
        args,
        "test-services-flood",
        FLOOD_ROWS,
        "debug-log  flood check: process",
        std::time::Duration::from_secs(1),
        judge_flood,
    )
}

/// How many services `test-services-share` boots, each at [`SHARE_RATE`]: their rates
/// together the services' whole share, their bursts together the whole ring. Nine would
/// pass the share's rate too, but the description refuses rates past it together
/// (L.object.400), so the share is tested where only it holds the bursts.
const SHARE_SERVICES: u64 = 8;

/// The most a service's row may ask, bytes a second (`SERVICE_LOG_RATE_MAX`).
const SHARE_RATE: u64 = 2048;

/// The services' share of the debug log: an eighth of the kernel's 128 KiB ring, bytes a
/// second, and its burst.
const SHARE: u64 = 16384;

/// `cargo xtask test-services-share --kernel-profile max`: eight services, each a unit
/// with no link at the most rate a row may ask, flood the debug log at once; every
/// flooder's own check holds, and every service together takes no more than the share's
/// burst and its rate since the first took (NS-12, L.object.403).
///
/// Verifies: L.object.401, L.object.403, L.object.404
fn test_services_share(args: &Args) -> Result<()> {
    let rows: String = (1..=SHARE_SERVICES)
        .map(|n| {
            format!(
                "[[partition]]\nname = \"share{n}\"\nimage = \"sbin/service-probe\"\nrole = \"service\"\n\
app = \"share{n}\"\nreserve_pages = 256\nlimit_bytes = 16777216\nrestarts = 0\nlog_rate = {SHARE_RATE}\n\n"
            )
        })
        .collect();
    boot_services(
        args,
        "test-services-share",
        &rows,
        "debug-log  flood check: process",
        std::time::Duration::from_secs(3),
        judge_share,
    )
}

/// The share row's verdict: every unit held its row and its rate; every flooder's flood
/// check held at its own rate; and on each check's line every service together took no
/// more than the share's burst and its rate since the first took, a line of slack a
/// service.
fn judge_share(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let units = usize::try_from(SHARE_SERVICES).unwrap_or(usize::MAX);
    let mut missing = probes_held(lines, units);
    let checks: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("debug-log  flood check: process"))
        .collect();
    if checks.len() < units {
        missing.push(format!("{units} flood checks, not {}", checks.len()));
    }
    for line in checks {
        judge_flood_check(line, SHARE_RATE, &mut missing);
        let together = number_after(line, " together took ");
        let ms = number_after(line, " bytes in ");
        let most = (SHARE.saturating_mul(ms) / 1000).saturating_add(SHARE + SHARE_SERVICES * LINE);
        if together > most {
            missing.push(format!(
                "every service together past the services' share: at most {most} bytes in {ms} ms, not {together}"
            ));
        }
    }
    verdict(
        arch,
        "test-services-share",
        &missing,
        "eight services at the most rate held together to the services' share, every marker still readable",
    )
}

/// The fixture `test-services-manifest` reads: an app.toml of this repository's own test
/// program, so that no app is named (NATIVE-SERVICES-MANIFEST.md §8).
const FIXTURE: &str = "tools/common/data/service-fixture";

/// `cargo xtask test-services-manifest --kernel-profile max`: the fixture's `[service]`
/// through the generator (`crate::services`), `gen-partitions.py` and `check-partitions.py`
/// with the platform's policy, booted: each unit holds its row, its handed executable and
/// data image sealed; and the checker's rendering of the description, digests left out, is
/// the committed one (NS-5a, ledger 11725).
///
/// Verifies: H.DEV.17
fn test_services_manifest(args: &Args) -> Result<()> {
    let folder = paths::workspace_root().join(FIXTURE);
    let text = std::fs::read_to_string(folder.join("app.toml"))
        .map_err(|error| Error::new(format!("{FIXTURE}/app.toml: {error}")))?;
    let recipe = ferrix_pkg::manifest::recipe(&text)
        .map_err(|error| Error::new(format!("{FIXTURE}/app.toml: {error}")))?;
    let rows = crate::services::rows(&[&recipe])?
        .ok_or_else(|| Error::new(format!("{FIXTURE}/app.toml has no [service]")))?;
    let bundle = std::fs::read(folder.join("share/bundle"))
        .map_err(|error| Error::new(format!("{FIXTURE}/share/bundle: {error}")))?;
    let extra = [crate::ports::File {
        path: "usr/share/fixture/bundle".to_owned(),
        mode: 0o644,
        content: crate::ports::Content::Bytes(bundle),
    }];
    boot_services_with(
        args,
        "test-services-manifest",
        &rows,
        &extra,
        "service fixture stays down",
        std::time::Duration::from_secs(1),
        judge_manifest,
    )?;
    let root = paths::target_dir().join("services");
    let rendered = root.join("services.txt");
    let (description, root_text, rendered_text) = (
        root.join("partitions").display().to_string(),
        root.display().to_string(),
        rendered.display().to_string(),
    );
    python_with(
        "tools/common/check/check-partitions.py",
        &[
            description.as_str(),
            root_text.as_str(),
            "--policy",
            crate::services::POLICY,
            "--render",
            rendered_text.as_str(),
            "--no-digests",
        ],
    )?;
    let want = std::fs::read_to_string(folder.join("services.txt")).unwrap_or_default();
    let got = std::fs::read_to_string(&rendered).map_err(|e| Error::new(e.to_string()))?;
    if got != want {
        let verdict = format!(
            "test-services-manifest: the rendering ({rendered_text}) is not {FIXTURE}/services.txt"
        );
        println!("{verdict}\n{got}");
        return Err(Error::new(verdict));
    }
    println!("test-services-manifest: the rendering is {FIXTURE}/services.txt");
    Ok(())
}

/// The manifest row's verdict: each unit's first start holds its row, the front its two
/// handed images (an executable and a data image) sealed, and the service stays down.
fn judge_manifest(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let mut missing: Vec<String> = Vec::new();
    for wanted in [
        "service-probe  front start 0: holds its job, the log alone, 2 sealed images and 1 channels: the SERVICE row",
        "service-probe  back start 0: holds its job, the log alone, 0 sealed images and 1 channels: the SERVICE row",
        "service fixture stays down",
    ] {
        if !lines.iter().any(|line| line.contains(wanted)) {
            missing.push(wanted.to_owned());
        }
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.contains("service-probe  FAILED"))
    {
        missing.push(format!("a unit's own check: {}", line.trim()));
    }
    verdict(
        arch,
        "test-services-manifest",
        &missing,
        "the fixture's [service] became rows the policy allows, and each unit holds its row",
    )
}

/// Boot `rows` as the description's services under a personality=user profile, and judge
/// the boot's lines with `judge` once one holds `until` and the boot has said what it says
/// in `settle` more.
fn boot_services(
    args: &Args,
    row: &str,
    rows: &str,
    until: &str,
    settle: std::time::Duration,
    judge: fn(paths::Arch, &[String]) -> Result<()>,
) -> Result<()> {
    boot_services_with(args, row, rows, &[], until, settle, judge)
}

/// Stage the test images whose digests go into the service description.
fn stage_service_images(root: &std::path::Path, natives: &[native::Built]) -> Result<()> {
    let image_dir = root.join("sbin");
    std::fs::create_dir_all(&image_dir).map_err(|e| Error::new(e.to_string()))?;
    for name in [
        "std-hello",
        "partition-hello",
        "service-probe",
        "service-heavy",
        "service-echo",
        "btrfsd",
        "devmgr",
    ] {
        if let Some(built) = natives.iter().find(|built| built.name == name) {
            std::fs::write(image_dir.join(name), &built.bytes)
                .map_err(|e| Error::new(e.to_string()))?;
        }
    }
    Ok(())
}

/// The test programs of `row`'s image: its units, and what one of them is handed.
fn test_units(row: &str) -> &'static [&'static native::Program] {
    match row {
        "test-native-std" => &[&native::STD_HELLO],
        SHORT_ROW => &[
            &native::PARTITION_HELLO,
            &native::SERVICE_PROBE,
            &native::SERVICE_HEAVY,
        ],
        _ => &[&native::PARTITION_HELLO, &native::SERVICE_PROBE],
    }
}

/// [`boot_services`], with `extra` files in the image beside the rows' images.
fn boot_services_with(
    args: &Args,
    row: &str,
    rows: &str,
    extra: &[crate::ports::File],
    until: &str,
    settle: std::time::Duration,
    judge: fn(paths::Arch, &[String]) -> Result<()>,
) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(format!(
            "{row} is for a personality=user profile: --kernel-profile max"
        )));
    }
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 2048;
    }
    // With `--net` (test-services alone), a second service, `echo`, has a network link
    // (NATIVE-SERVICES-NET.md §2, §7, NS-6a): the image carries `netd`, which takes the
    // kernel's declaration, the Linux side's DHCP client, which takes the lease netd
    // follows, and a forward from the host to the guest's TCP 7, which the unit answers.
    let net = args.net && row == "test-services";
    let mut echo_port = None;
    if net {
        // SAFETY: xtask is one thread here, before any build that reads it.
        unsafe { std::env::set_var("FERRIX_TEST_NETD", "1") };
        let host = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map(|address| address.port())
            .map_err(|e| Error::new(format!("no free port on the loopback: {e}")))?;
        args.forwards
            .push(crate::gateway::Forward { host, guest: 7 });
        echo_port = Some(host);
    }
    for arch in args.arches()? {
        let loader = cargo::build_loader(arch, args.release)?;
        let target = paths::target_dir();
        let mut natives = native::build(arch, args.release)?;
        for program in test_units(row) {
            natives.push(native::build_one(arch, args.release, &target, program)?);
        }
        // Under `--net` the Linux side runs its DHCP client in a shell, as an image that
        // grants a port must (NATIVE-SERVICES-NET.md §5.1: without `-q`, so it renews).
        let (kernel, more) = if net {
            natives.push(native::build_one(
                arch,
                args.release,
                &target,
                &native::SERVICE_ECHO,
            )?);
            net_side(arch, &args)?
        } else if [RETURN_ROW, FAILED_ROW, SHORT_ROW].contains(&row) {
            let busybox = crate::program_for(args.init.as_deref().unwrap_or("ferrousli"), arch)?;
            let more = crate::shell::netd_carried(&busybox)?;
            let kernel =
                cargo::build_kernel_with_init(arch, args.release, &busybox, RETURN_SCRIPT)?;
            (kernel, more)
        } else {
            (cargo::build_kernel(arch, args.release)?, Vec::new())
        };
        let root = target.join("services");
        stage_service_images(&root, &natives)?;
        // Under `fs=server` the file server's row first, as every such image has it.
        let server = if flags.value("fs") == Some("server") {
            "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n"
        } else {
            ""
        };
        for file in extra {
            if let crate::ports::Content::Bytes(bytes) = &file.content {
                crate::services::write_under(&root, &file.path, bytes)?;
            }
        }
        let echo = if net { ECHO_ROWS } else { "" };
        let rows = format!("{server}{rows}{echo}");
        let description = described_for(row, &root, &rows)?;
        if net {
            crate::dhcp::hold_the_lease(&description, NET_SCRIPT)?;
        }
        let carried: Vec<crate::ports::File> = [description.clone()]
            .into_iter()
            .chain(extra.iter().cloned())
            .chain(more.iter().cloned())
            .collect();
        let initramfs = initramfs::build(None, &natives, None, &carried)?;
        let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
        // Judged in the hook, on every line to here, so that the verdict on the service is
        // given whatever the boot's own checks say after it.
        let _lines = qemu::watch_then(arch, &image, &kernel, &args, until, |watching| {
            judge_in_hook(watching, (arch, row), (echo_port, settle), judge)
        })?;
        if net {
            planted_overlap(
                arch,
                &args,
                &root,
                &rows,
                (&natives, more.clone()),
                (&loader, &kernel),
            )?;
            restarted_netd(
                arch,
                &args,
                (description, more),
                (&natives, echo_port),
                (&loader, &kernel),
            )?;
        }
    }
    Ok(())
}

/// The case of a `netd` started again (F-147, ledger 11820; ledger 12919, B1.7): the same
/// image, whose first `netd` ends by itself while a client of the unit's is connected. The
/// next one is given the kernel's declaration by `devmgr` and must know the unit by it as the
/// first did, never take its end for a partition's -- no `CORE_OPEN` reaches the unit, which
/// would answer one and be given a partition port, outside the steering table -- and the
/// client must be answered on the connection it had.
///
/// The gateway's lease is a day, so nothing tells the next `netd` the machine's address in
/// this boot but what the last one kept; and the unit's ring must be in the memory it had,
/// which it cannot let go of.
fn restarted_netd(
    arch: paths::Arch,
    args: &Args,
    (description, more): (crate::ports::File, Vec<crate::ports::File>),
    (built, host): (&[native::Built], Option<u16>),
    (loader, kernel): (&std::path::Path, &cargo::Kernel),
) -> Result<()> {
    /// How long the first `netd` lives on after the unit's second start, in seconds.
    const LIVES: &str = "8";
    let host = host.ok_or_else(|| Error::new("no forward to the unit"))?;
    // SAFETY: xtask is one thread here; the variable is gone again before anything else
    // is built.
    unsafe { std::env::set_var("FERRIX_TEST_NETD_UNIT_DIES_AFTER", LIVES) };
    let rebuilt = native::build(arch, args.release);
    // SAFETY: as above.
    unsafe { std::env::remove_var("FERRIX_TEST_NETD_UNIT_DIES_AFTER") };
    let mut natives = rebuilt?;
    natives.extend(
        built
            .iter()
            .filter(|program| {
                ["partition-hello", "service-probe", "service-echo"].contains(&program.name)
            })
            .cloned(),
    );
    let mut carried = vec![description];
    carried.extend(more);
    let initramfs = initramfs::build(None, &natives, None, &carried)?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, None)?;
    let mut verdict = Ok(());
    let _lines = qemu::watch_then(arch, &image, kernel, args, UNIT_UP, |watching| {
        let kept = over_a_restart(watching, host)?;
        println!("  {arch}: one connection to the unit across netd's end: {kept}");
        // Long enough for a unit sent `CORE_OPEN` to answer it and be given its port.
        let while_it_may = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let _ = watching.read_more(while_it_may, |_| false)?;
        let lines: Vec<String> = watching
            .lines()
            .iter()
            .chain(watching.after())
            .cloned()
            .collect();
        verdict = judge_restarted(arch, &lines, &kept);
        Ok(())
    })?;
    verdict
}

/// The unit's line once it has its ring and the machine's address.
const UNIT_UP: &str = "service-echo  up at";
/// `devmgr`'s line when `netd` ended and was started again.
const RESTARTED: &str = "devmgr   netd ended: started again";
/// What the next `netd` says of the unit's declaration (`L.object.397`), of the address it
/// found and of the unit's ring, and the unit.
const KEPT_LINES: [&str; 4] = [
    "netd     unit 0 (row 3) declared: 1 TCP",
    "netd     the last netd kept the machine's address: IPv4 true",
    "netd     unit 0 goes on: a ring in the memory it had",
    "service-echo  the ring is in the memory it had",
];
/// What [`over_a_restart`] says when all of it held.
const KEPT: &str = "answered before and after";

/// A client of the unit's second start, connected before `netd` ends and answered after, on
/// the one connection; or what went wrong.
fn over_a_restart(watching: &mut qemu::Watching<'_>, host: u16) -> Result<String> {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};
    // The first start plants its frames at its first client and ends.
    let first = echo_through(host);
    let second = Instant::now() + Duration::from_secs(60);
    if !watching.read_more(second, |after| {
        after.iter().any(|line| line.contains(UNIT_UP))
    })? {
        return Ok(format!("the unit did not start again after {first}"));
    }
    let Ok(mut client) = std::net::TcpStream::connect(("127.0.0.1", host)) else {
        return Ok("no connection".to_owned());
    };
    let _ = client.set_read_timeout(Some(Duration::from_secs(120)));
    let mut ask = |what: &[u8]| {
        let mut got = vec![0_u8; what.len()];
        client
            .write_all(what)
            .and_then(|()| client.read_exact(&mut got))
            .map(|()| got == what)
    };
    // Past its time `netd` ends at the next thing that wakes it, which this client's asking
    // is: that one is answered by the next `netd`.
    let until = Instant::now() + Duration::from_secs(60);
    let mut before = 0;
    loop {
        match ask(b"over netd's end\n") {
            Ok(true) => before += 1,
            other => return Ok(format!("not answered after {before} times: {other:?}")),
        }
        let second = Instant::now() + Duration::from_secs(1);
        if watching.read_more(second, |after| {
            after.iter().any(|line| line.contains(RESTARTED))
        })? {
            break;
        }
        if Instant::now() > until {
            return Ok(format!("answered {before} times, and netd never ended"));
        }
    }
    match ask(b"after netd ended\n") {
        Ok(true) if before > 1 => Ok(KEPT.to_owned()),
        other => Ok(format!(
            "answered {before} times to netd's end, then: {other:?}"
        )),
    }
}

/// How many partitions and units `netd`'s first line in `lines` says it serves.
fn known(lines: &[String]) -> Option<(usize, usize)> {
    lines.iter().find_map(|line| {
        let (_, rest) = line.split_once("netd     up: ")?;
        let (partitions, units) = rest.split_once(" partitions, ")?;
        let units = units.split_whitespace().next()?;
        Some((partitions.parse().ok()?, units.parse().ok()?))
    })
}

/// F-147's verdict on the lines of a boot whose `netd` was started again.
fn judge_restarted(arch: paths::Arch, lines: &[String], kept: &str) -> Result<()> {
    let restart = lines
        .iter()
        .position(|line| line.contains(RESTARTED))
        .unwrap_or(lines.len());
    let after = lines.get(restart..).unwrap_or_default();
    let mut missing: Vec<String> = Vec::new();
    if kept != KEPT {
        missing.push(format!("the client's one connection: {kept}"));
    }
    for line in KEPT_LINES {
        if !after.iter().any(|said| said.contains(line)) {
            missing.push(format!("'{line}' after the restart"));
        }
    }
    if let Some(line) = after
        .iter()
        .find(|line| line.contains("service-echo  answered CORE_OPEN"))
    {
        missing.push(format!(
            "took a unit's end for a partition's: `{}`",
            line.trim()
        ));
    }
    // The restarted netd knows the partitions and the units the first one knew, and not one
    // more or less of either.
    let before = known(lines.get(..restart).unwrap_or_default());
    match (before, known(after)) {
        (Some(first), Some(again)) if again == first && first.1 != 0 => {}
        (first, again) => missing.push(format!(
            "does not know what the first did: {again:?} partitions and units after the restart, {first:?} before"
        )),
    }
    if missing.is_empty() {
        println!(
            "{arch}: test-services --net: a restarted netd knew the unit by the kernel's declaration, took its end for no partition's (F-147), kept the machine's address and the unit's ring memory, and a client was answered over the connection it had"
        );
        Ok(())
    } else {
        Err(Error::new(format!(
            "{arch}: test-services --net, netd started again: {}",
            missing.join("; ")
        )))
    }
}

/// The flood row's verdict: the unit held its row, and could neither raise its own job's
/// rate nor give its child job one; the kernel's flood check said its marker
/// is still readable, and what the unit wrote before the marker is within its burst (eight
/// seconds of its rate) and a second more, and after it within its rate over the check's
/// time and a second more, a line of slack each.
fn judge_flood(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let mut missing = probes_held(lines, 1);
    let checks: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("debug-log  flood check: process"))
        .collect();
    match checks.first() {
        None => missing.push("the kernel's flood check".to_owned()),
        Some(line) => judge_flood_check(line, FLOOD_RATE, &mut missing),
    }
    verdict(
        arch,
        "test-services-flood",
        &missing,
        "the flooding service held to its rate, the kernel's marker still readable",
    )
}

/// A flooder's line of debug log: what it took and refused, as the kernel's flood check
/// counts them.
const LINE: u64 = 84;

/// The units' own lines, `units` of each: each held its row, and neither raised its own
/// job's rate nor gave its child job one; and no unit's check FAILED.
fn probes_held(lines: &[String], units: usize) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    for held in [
        "service-probe  flood start 0: holds its job, the log alone, 0 sealed images and 0 channels: the SERVICE row",
        "service-probe  flood start 0: its own job's debug-log rate not raised, its child job's not set",
    ] {
        let said = lines.iter().filter(|line| line.contains(held)).count();
        if said < units {
            missing.push(format!("{units} of `{held}`, not {said}"));
        }
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.contains("service-probe  FAILED"))
    {
        missing.push(format!("a unit's own check: {}", line.trim()));
    }
    missing
}

/// The number after `word` in `line`, `u64::MAX` for none.
fn number_after(line: &str, word: &str) -> u64 {
    line.split_once(word)
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|number| number.parse().ok())
        .unwrap_or(u64::MAX)
}

/// One flooder's flood check, at `rate` bytes a second: the kernel's marker still readable,
/// what it took before the marker within its burst (eight seconds of its rate) and a second
/// more, and after it within its rate over the check's time and a second more, a line of
/// slack each.
fn judge_flood_check(line: &str, rate: u64, missing: &mut Vec<String>) {
    if !line.contains("the kernel's marker is still readable") {
        missing.push(format!(
            "the kernel's marker readable, not: {}",
            line.trim()
        ));
    }
    let before = number_after(line, " wrote ");
    let most = 9 * rate + LINE;
    if before > most {
        missing.push(format!(
            "at most {most} bytes before the marker, not {before}"
        ));
    }
    let after = number_after(line, " before the marker, then ");
    let ms = number_after(line, " in ");
    if ms == u64::MAX {
        missing.push(format!("the check's time, in: {}", line.trim()));
    }
    let most = (rate.saturating_mul(ms) / 1000).saturating_add(rate + LINE);
    if after > most {
        missing.push(format!(
            "at most {most} bytes in the check's {ms} ms, not {after}"
        ));
    }
}

/// The wall clock a native program reads (NATIVE-SERVICES.md §8, NS-11a, L.object.421):
/// with the boot's line naming the offset it set, every front's answer equals, to the
/// second, that offset plus the monotonic clock read just before and just after it; with
/// firmware's clock missing, every front is refused `BAD_STATE`.
fn judge_wall_clock(lines: &[String], missing: &mut Vec<String>) {
    const SET: &str = " seconds since the epoch, from firmware's clock, at offset ";
    const UNSET: &str = "firmware has no clock: the wall clock is unset";
    const READ: &str = ": wall clock ";
    let offset = lines.iter().find_map(|line| {
        let rest = line.split_once(SET)?.1;
        rest.trim().trim_end_matches(" ns").parse::<i64>().ok()
    });
    let unset = lines.iter().any(|line| line.contains(UNSET));
    let reads: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("service-probe  front start") && line.contains(READ))
        .collect();
    if reads.is_empty() {
        missing.push("a front's reading of the wall clock".to_owned());
    }
    match (offset, unset) {
        (Some(offset), false) => {
            for line in reads {
                let seconds = number_after(line, READ);
                let before = number_after(line, " between monotonic ");
                let after = number_after(line, " and ");
                let second = |now: u64| (i128::from(now) + i128::from(offset)) / 1_000_000_000;
                let answer = i128::from(seconds);
                if seconds == u64::MAX
                    || before == u64::MAX
                    || after == u64::MAX
                    || answer < second(before)
                    || answer > second(after)
                {
                    missing.push(format!(
                        "the wall clock to the second at offset {offset} ns: {}",
                        line.trim()
                    ));
                }
            }
        }
        (None, true) => {
            for line in reads {
                if !line.contains("wall clock refused: BadState") {
                    missing.push(format!("BAD_STATE while unset: {}", line.trim()));
                }
            }
        }
        _ => missing
            .push("the boot's one clock line: the offset it set, or the clock unset".to_owned()),
    }
}

/// The row's verdict: `missing` empty, or each thing missing, said and returned.
fn verdict(arch: paths::Arch, row: &str, missing: &[String], passed: &str) -> Result<()> {
    if missing.is_empty() {
        println!("{arch}: {row}: {passed}");
        return Ok(());
    }
    let verdict = format!("{arch}: {row}: {}", missing.join("; "));
    println!("{verdict}");
    Err(Error::new(verdict))
}

/// The row's verdict on its lines: every start's units each holding the SERVICE row, the
/// front answered on a channel of its own start and its one VMO mapped twice sharing pages, each restart after every job of the last
/// ended and none of an earlier start heard from after a later one began (11581 R1), and
/// the service down once its restarts are spent.
fn judge_services(arch: paths::Arch, lines: &[String]) -> Result<()> {
    let at = |wanted: &str| lines.iter().position(|line| line.contains(wanted));
    let mut missing: Vec<String> = Vec::new();
    for start in 0..STARTS {
        for wanted in [
            format!(
                "service-probe  front start {start}: holds its job, the log alone, 2 sealed images and 1 channels: the SERVICE row"
            ),
            format!(
                "service-probe  back start {start}: holds its job, the log alone, 0 sealed images and 1 channels: the SERVICE row"
            ),
            format!(
                "service-probe  front start {start}: answered by start {start}, on a channel of this start"
            ),
            format!("service-probe  front start {start}: one VMO mapped twice shares its pages"),
            // The row's one `log` link is the back's (L.object.436).
            format!(
                "service-probe  back start {start}: reads the kernel log to its end, its own line in it"
            ),
            format!("service-probe  front start {start}: the kernel log refused: AccessDenied"),
        ] {
            if at(&wanted).is_none() {
                missing.push(wanted);
            }
        }
    }
    judge_wall_clock(lines, &mut missing);
    // The probe service's three ends; with `--net` the echo unit's restart is one more.
    let echo_restarts = usize::from(
        lines
            .iter()
            .any(|line| line.contains("service-echo  up at")),
    );
    let emptied = lines
        .iter()
        .filter(|line| line.contains("jobs killed and empty before any unit starts again"))
        .count();
    if emptied != STARTS as usize + echo_restarts {
        missing.push(format!(
            "{STARTS} services' ends with every job killed and empty, not {emptied}"
        ));
    }
    if at("service probe is down: no restart left; started again in ").is_none() {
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
    if let Some(down) = at("service probe is down")
        && lines
            .iter()
            .skip(down)
            .any(|line| line.contains("service-probe  back start"))
    {
        missing.push("R1: a unit spoke after its service was down".to_owned());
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
