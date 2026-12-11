//! `cargo xtask test-app --app NAME --test NAME`: one of an app's own QEMU
//! rows, its `[[test]]` in `app.toml` (`docs/APPS.md` §3.3), run by name.
//!
//! Nothing here, and no row of this tree, names an app: the row lives in the
//! app's folder and is run from the command line, through `gate.sh run` like
//! any xtask command. `--apps-commit SHA` runs it at a pushed commit of the
//! apps repository rather than at the one `components.toml` pins, so an app's
//! work is gated without a branch here that pins it.
//!
//! The image is the one `test-apps` boots -- zinc as the first program, the
//! app's package and the packages it depends on installed -- with
//! ferrousli's busybox beside it when one is installed, for the commands a
//! row needs around its own (`sleep`, `ip`, `udhcpc`). The shell runs the
//! row's `guest` command line and says how it ended. A row with a `host`
//! script keeps the guest up while the host runs that script against it,
//! reaching the guest's `forward` ports through the gateway; the guest is
//! stopped when the script ends.
//!
//! The row passes when the guest command exited 0, the host script (if any)
//! exited 0, and every `expect` is in a line the boot printed after the row
//! started, or in a line of the host script's output.
//!
//! A row with `rows` names a file in the app's folder in `gen-partitions.py`'s
//! form: native-service rows (`docs/microkernel/NATIVE-SERVICES.md` §3.4) whose
//! images are paths of the carried packages. Under a `personality=user`
//! profile they become this image's description, through `gen-partitions.py`
//! and `check-partitions.py` as every description does, and the partition
//! manager starts them. This module alone honours the key, and only for the
//! row's own image: no image a person runs carries a service row until the
//! per-service debug-log bound (NS-12) lands and an app's `[service]` table
//! becomes rows (NS-5a).
//!
//! A row whose rows, or whose services' rows, give a native service a port (a
//! `net` link, NATIVE-SERVICES-NET.md) gets the platform's network as
//! `test-services --net` has it, whatever the app: `netd` among the native
//! programs, `dhcpc` carried and started on `eth0` without `-q` before the row's
//! command, and the gateway.

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ferrix_pkg::manifest::Test;

use super::{App, Fresh, PLACE, discover, install, package, read, with_dependencies};
use crate::args::Args;
use crate::paths::Arch;
use crate::{
    Error, Result, busybox, cargo, components, fat, flags, initramfs, native, qemu, shell, zinc,
};

/// The word the row's own lines start with, before the `:`. The script
/// spells it through a variable, so no line of the script itself, should the
/// boot ever echo it, reads as one of the row's.
const WORD: &str = "app-test";

/// The line the shell prints before the guest command, after [`WORD`].
const STARTED: &str = ": started";

/// The line the shell prints after the guest command, after [`WORD`],
/// followed by the command's status.
const GUEST_EXIT: &str = ": guest exit ";

/// `cargo xtask test-app`.
///
/// # Errors
///
/// No single `--app` or no `--test`; an app or a row of that name that is
/// not there; a profile or an architecture the row is not for; a build that
/// fails; and a row that does not pass, with what it lacked.
pub(crate) fn test_app(args: &Args) -> Result<()> {
    let [name] = args.apps.as_slice() else {
        return Err(Error::new(
            "test-app runs one app's row: --app NAME --test NAME",
        ));
    };
    let Some(wanted) = args.app_test.as_deref() else {
        return Err(Error::new(format!(
            "test-app needs --test NAME, one of {name}'s [[test]] rows"
        )));
    };
    if let Some(commit) = &args.apps_commit {
        components::check_out_at(PLACE, commit)?;
    }
    println!("  test-app: apps at {}", components::head_of(PLACE)?);
    let apps = discover()?;
    let Some(app) = apps.iter().find(|app| app.name() == name.as_str()) else {
        return Err(Error::new(format!("there is no app called {name}")));
    };
    let Some(test) = app.recipe.tests.iter().find(|test| test.name == wanted) else {
        let names: Vec<&str> = app
            .recipe
            .tests
            .iter()
            .map(|test| test.name.as_str())
            .collect();
        return Err(Error::new(format!(
            "{name} has no [[test]] called {wanted}; it has: {}",
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            }
        )));
    };
    let profile = flags::asked_profile();
    if !test.profiles.contains(&profile) {
        return Err(Error::new(format!(
            "{name}'s row {wanted} is for the profiles {}, and this run's is {profile}: \
             give --kernel-profile",
            test.profiles.join(", ")
        )));
    }
    let args = for_the_row(args, test)?;
    for arch in args.arches()? {
        if !runs_on(app, test, arch) {
            return Err(Error::new(format!(
                "{name}'s row {wanted} does not run on {arch}"
            )));
        }
        run(&apps, app, test, arch, &args)?;
    }
    Ok(())
}

/// `args` with the row's memory and timeout where the command line gave
/// none, and a forward for each of its ports.
fn for_the_row(args: &Args, test: &Test) -> Result<Args> {
    let mut args = args.clone();
    if let (false, Some(memory)) = (args.memory_given, test.memory) {
        args.memory = memory;
    }
    if let (false, Some(timeout)) = (args.timeout_given, test.timeout) {
        args.timeout = timeout;
    }
    for &guest in &test.forward {
        args.forwards.push(crate::gateway::Forward {
            host: free_port()?,
            guest,
        });
        args.net = true;
    }
    Ok(args)
}

/// Whether `test` runs on `arch`: its own `arches`, or else its package's.
fn runs_on(app: &App, test: &Test, arch: Arch) -> bool {
    if test.arches.is_empty() {
        app.builds_for(arch)
    } else {
        test.arches.iter().any(|name| name == arch.name())
    }
}

/// A port on the host's loopback that nothing listens on now.
fn free_port() -> Result<u16> {
    TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| Error::new(format!("no free port on the loopback: {error}")))
}

/// [`script_with`] for a row whose image gives no port: the tests' view.
#[cfg(test)]
pub(super) fn script(app: &str, test: &Test) -> String {
    script_with(app, test, false)
}

/// The Linux side's network start-up for an image whose rows give a native service a port
/// (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.1, §7): `eth0` up and its DHCP client
/// running without `-q`, so that it holds and renews the machine's one lease, which `netd`
/// follows and tells the units; a few seconds for the lease before the row's command.
const NET_START: &str = "ip link set eth0 up\ndhcpc -i eth0 -t 5 -T 2 &\nsleep 5\n";

/// The script the shell runs: the row's start, with [`NET_START`] first when `net`, its
/// guest command, how that ended, and then either the shell's own end or, for a row with a
/// host script, a wait the host's end cuts short.
fn script_with(app: &str, test: &Test, net: bool) -> String {
    let mut script = format!(
        "PATH=/bin:/sbin:/usr/bin\nexport PATH\nw={WORD}\necho \"$w{STARTED} {app} {}\"\n",
        test.name
    );
    if net {
        script.push_str(NET_START);
    }
    script.push_str(test.guest.trim_end());
    script.push_str(&format!("\ns=$?\necho \"$w{GUEST_EXIT}$s\"\n"));
    if test.host.is_some() {
        script.push_str("while :; do sleep 3600; done\n");
    }
    script.push_str(&format!("exit {}\n", shell::STATUS));
    script
}

/// The description of a row's service rows (`rows`, a file in `app`'s folder),
/// written by `gen-partitions.py` and judged by `check-partitions.py` over the
/// image's files, as `etc/ferrix/partitions`. Under `fs=server` the file
/// server's row comes first, as every such image has it. Only under a
/// `personality=user` profile, whose partition manager starts service rows.
fn described_rows(
    app: &App,
    rows: &str,
    files: &[crate::ports::File],
    natives: &[native::Built],
) -> Result<crate::ports::File> {
    let flags = flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(format!(
            "{}'s row has service rows, which only a personality=user profile starts: \
             --kernel-profile max",
            app.name()
        )));
    }
    let path = app.dir.join(rows);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
    // The images' paths are the image's own: lay its files out where the
    // generator and the checker read them.
    let root = crate::paths::target_dir().join("app-rows").join(app.name());
    let _ = std::fs::remove_dir_all(&root);
    for file in files {
        if let crate::ports::Content::Bytes(bytes) = &file.content {
            write_under(&root, &file.path, bytes)?;
        }
    }
    let server = if flags.value("fs") == Some("server") {
        let btrfsd = natives
            .iter()
            .find(|built| built.name == "btrfsd")
            .ok_or_else(|| Error::new("fs=server and no btrfsd built"))?;
        write_under(&root, "sbin/btrfsd", &btrfsd.bytes)?;
        "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n"
    } else {
        ""
    };
    crate::first_processes::described(&root, &format!("{server}{text}"))
}

/// Write `bytes` at `path` under `root`, making its directories.
fn write_under(root: &std::path::Path, path: &str, bytes: &[u8]) -> Result<()> {
    let at = root.join(path);
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| Error::new(format!("{}: {error}", parent.display())))?;
    }
    std::fs::write(&at, bytes).map_err(|error| Error::new(format!("{}: {error}", at.display())))
}

/// The carried apps' native services' rows for this row's image (NS-5a): the row's test
/// service file in its app's place when it names one (NATIVE-SERVICES-MANIFEST §7, D1), each
/// app's `[service]` otherwise. With a row's `rows` too, the initramfs refuses the image: one
/// source of rows.
fn service_mark(app: &App, test: &Test, carried: &[App]) -> Result<Option<crate::ports::File>> {
    let recipes: Vec<&ferrix_pkg::manifest::Recipe> =
        carried.iter().map(|other| &other.recipe).collect();
    let Some(path) = &test.service else {
        return crate::services::marked(&recipes);
    };
    let text = std::fs::read_to_string(app.dir.join(path))
        .map_err(|error| Error::new(format!("{}: {path}: {error}", app.name())))?;
    let service = ferrix_pkg::service::read_test_file(&text, app.name(), &app.recipe.files)
        .map_err(|error| Error::new(format!("{}: {path}: {error}", app.name())))?;
    crate::services::allow_test_rows();
    crate::services::marked_for_test(&recipes, app.name(), &service)
}

/// Whether the image's files carry service rows that begin with the TPM row: the rows mark an
/// image build leaves for its initramfs, an app's or a test's.
fn carries_tpm_row(files: &[crate::ports::File]) -> bool {
    files.iter().any(|file| {
        (file.path == crate::services::MARK || file.path == crate::services::TEST_MARK)
            && matches!(&file.content, crate::ports::Content::Bytes(bytes)
                if bytes.starts_with(crate::services::TPM_ROW.as_bytes()))
    })
}

/// An swtpm of the row's own, its state fresh, when the image's description has the TPM row
/// (an app's `[[service.tpm]]`) on x86-64, and `args` to boot with it through tpm-crb, as the
/// TPM rows do (docs/microkernel/TPM-SEALED-KEYS.md section 9): without one the kernel stops
/// the boot. The swtpm, and its state, are gone when it drops.
fn swtpm_for(
    files: &[crate::ports::File],
    arch: Arch,
    (name, test): (&str, &Test),
    args: &Args,
) -> Result<(Option<crate::tpm_rows::Swtpm>, Args)> {
    let mut booted = args.clone();
    if !carries_tpm_row(files) || arch != Arch::X86_64 {
        return Ok((None, booted));
    }
    println!("  {arch}: the description has the TPM row: tpm-crb and a fresh swtpm");
    let swtpm = crate::tpm_rows::Swtpm::start(&format!("app-{name}-{}", test.name))?;
    booted.tpm_ctrl = Some(swtpm.ctrl());
    Ok((Some(swtpm), booted))
}

/// Whether rows in `gen-partitions.py`'s form give a native service a port: a `[[link]]`
/// whose `kind` is `net`, however it is spaced.
fn grants_a_port(rows: &str) -> bool {
    rows.lines().any(|line| {
        let tight: String = line
            .split('#')
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        tight == "kind=\"net\""
    })
}

/// Whether the row's image gives a native service a port: its `rows` file or its services'
/// rows (an app's `[service]`, or the row's test service file) hold a `net` link. Such an
/// image gets the platform's network as `test-services --net` has it: `netd`, the Linux
/// side's DHCP client and its start-up, and the gateway.
fn network_rows(app: &App, test: &Test, mark: Option<&crate::ports::File>) -> Result<bool> {
    let in_rows = match &test.rows {
        Some(rows) => {
            let path = app.dir.join(rows);
            let text = std::fs::read_to_string(&path)
                .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
            grants_a_port(&text)
        }
        None => false,
    };
    let in_mark = mark.is_some_and(|file| {
        matches!(&file.content, crate::ports::Content::Bytes(bytes)
            if grants_a_port(&String::from_utf8_lossy(bytes)))
    });
    Ok(in_rows || in_mark)
}

/// ferrousli's busybox beside the row, if one is installed; a row with a host script needs it.
fn busybox_beside(arch: Arch, name: &str, test: &Test) -> Result<Option<std::path::PathBuf>> {
    let busybox = busybox::installed_program(arch);
    match &busybox {
        Some(path) => println!(
            "  {arch}: ferrousli's busybox beside the row: {}",
            path.display()
        ),
        None if test.host.is_some() => {
            return Err(Error::new(format!(
                "{arch}: {name}'s row {} has a host script, and the guest waits for it with \
                 busybox's sleep: `cargo xtask busybox --arch {arch}`",
                test.name
            )));
        }
        None => println!("  {arch}: no busybox installed; the row has zinc and its packages"),
    }
    Ok(busybox)
}

/// `args`, and `files`, for an image that gives a native service a port when `net`:
/// `netd` among the native programs, `dhcpc` carried, and the gateway.
fn with_network(
    net: bool,
    arch: Arch,
    args: &Args,
    files: &mut Vec<crate::ports::File>,
) -> Result<Args> {
    let mut networked = args.clone();
    if net {
        println!("  {arch}: the rows give a native service a port: netd, dhcpc and the gateway");
        // SAFETY: xtask is one thread here, before the native build that reads it.
        unsafe { std::env::set_var("FERRIX_TEST_NETD", "1") };
        files.extend(crate::dhcp::carried(arch)?);
        networked.net = true;
    }
    Ok(networked)
}

/// Build the image for `test` on `arch`, boot it, and judge it.
fn run(apps: &[App], app: &App, test: &Test, arch: Arch, args: &Args) -> Result<()> {
    let name = app.name();
    let carried = with_dependencies(
        apps.iter()
            .filter(|other| other.builds_for(arch))
            .cloned()
            .collect(),
        |other| other.name() == name,
    );
    let mut packages = Vec::new();
    for other in &carried {
        let fresh = if other.name() == name {
            Fresh::Always
        } else {
            Fresh::UnlessBuilt
        };
        let Some(path) = package(other, arch, args.release, fresh)? else {
            return Err(Error::new(format!(
                "{arch}: {} has no package, and {name}'s row needs it",
                other.name()
            )));
        };
        packages.push(read(&path)?);
    }
    let mut files = install(&packages)?;
    let program = zinc::built(arch)?.ok_or_else(|| {
        Error::new(format!(
            "zinc is not built for {arch}, and test-app runs the row in it"
        ))
    })?;
    let busybox = busybox_beside(arch, name, test)?;
    let mark = service_mark(app, test, &carried)?;
    let net = network_rows(app, test, mark.as_ref())?;
    let networked = with_network(net, arch, args, &mut files)?;
    let args = &networked;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel =
        cargo::build_kernel_with_init(arch, args.release, &program, &script_with(name, test, net))?;
    let natives = native::build(arch, args.release)?;
    if let Some(rows) = &test.rows {
        let description = described_rows(app, rows, &files, &natives)?;
        crate::dhcp::hold_the_lease(&description, &script(name, test))?;
        files.push(description);
    }
    files.extend(mark);
    let archive = initramfs::build(busybox.as_deref(), &natives, None, &files)?;
    let image = fat::write_image_with(
        arch,
        &loader,
        &kernel,
        &archive,
        crate::image_cmdline(args).as_deref(),
    )?;
    let (_swtpm, booted) = swtpm_for(&files, arch, (name, test), args)?;
    let args = &booted;
    println!(
        "  {arch}: {name}'s row {} under {} with {} MiB (timeout {}s)",
        test.name,
        flags::asked_profile(),
        args.memory,
        args.timeout
    );
    let mut host_lines: Vec<String> = Vec::new();
    let mut host_status: Option<String> = None;
    let lines = match &test.host {
        None => qemu::watch_then(arch, &image, &kernel, args, shell::EXITED, |_| Ok(()))?,
        Some(host) => {
            let until = format!("{WORD}{GUEST_EXIT}");
            qemu::watch_then(arch, &image, &kernel, args, &until, |watching| {
                let exited = guest_status(watching.lines());
                if exited.as_deref() == Some("0") {
                    let (lines, status) = run_host(app, host, arch, args)?;
                    host_lines = lines;
                    host_status = Some(status);
                } else {
                    host_status = Some("not run: the guest command failed".to_owned());
                }
                watching.read_what_was_said(Duration::from_secs(2))?;
                watching.stop_when_done();
                Ok(())
            })?
        }
    };
    judge(
        arch,
        name,
        test,
        &lines,
        &host_lines,
        host_status.as_deref(),
    )
}

/// The guest command's status, from the row's line in `lines`.
fn guest_status(lines: &[String]) -> Option<String> {
    let marker = format!("{WORD}{GUEST_EXIT}");
    lines.iter().find_map(|line| {
        line.split_once(&marker)
            .map(|(_, status)| status.trim().to_owned())
    })
}

/// Run the row's host script in the app's folder, with each forwarded port
/// in `APP_TEST_PORT_<guest port>`, and return its output's lines and how it
/// ended: `0` when it passed.
fn run_host(app: &App, host: &str, arch: Arch, args: &Args) -> Result<(Vec<String>, String)> {
    let script = app.dir.join(host);
    if !script.is_file() {
        return Err(Error::new(format!(
            "{}: the row's host script {host} is not there",
            app.dir.display()
        )));
    }
    let mut command = Command::new("bash");
    let _ = command
        .args(["-c", "exec bash \"$1\" 2>&1", "app-test-host"])
        .arg(&script)
        .current_dir(&app.dir)
        .env("APP_TEST_DIR", &app.dir)
        .env("APP_TEST_ARCH", arch.name())
        .env("APP_TEST_HOST", Ipv4Addr::LOCALHOST.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for forward in &args.forwards {
        let _ = command.env(
            format!("APP_TEST_PORT_{}", forward.guest),
            forward.host.to_string(),
        );
    }
    println!("  {arch}: the guest is up; running {host} on the host");
    let mut child = command
        .spawn()
        .map_err(|error| Error::new(format!("could not start bash for {host}: {error}")))?;
    let (sender, receiver) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        let _ = std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::io::Result::ok)
            {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    let mut lines = Vec::new();
    let status = loop {
        while let Ok(line) = receiver.try_recv() {
            println!("  host| {line}");
            lines.push(line);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break status
                    .code()
                    .map_or_else(|| status.to_string(), |code| code.to_string());
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break format!("killed after {}s", args.timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(Error::new(format!("waiting for {host}: {error}"))),
        }
    };
    // What the script printed last, after the reader saw it end.
    for line in receiver.try_iter() {
        println!("  host| {line}");
        lines.push(line);
    }
    Ok((lines, status))
}

/// Whether the row passed: the guest command exited 0, the host script did
/// too, and every `expect` is in a line after the row's start or of the
/// host's output.
pub(super) fn judge(
    arch: Arch,
    app: &str,
    test: &Test,
    lines: &[String],
    host_lines: &[String],
    host_status: Option<&str>,
) -> Result<()> {
    let started = format!("{WORD}{STARTED} {app} {}", test.name);
    let after: &[String] = lines
        .iter()
        .position(|line| line.trim_end().ends_with(&started))
        .and_then(|at| lines.get(at + 1..))
        .unwrap_or_default();
    let mut wrong: Vec<String> = Vec::new();
    if after.is_empty() && !lines.iter().any(|line| line.trim_end().ends_with(&started)) {
        wrong.push(format!("the row never started (no `{started}`)"));
    }
    match guest_status(after).as_deref() {
        Some("0") => {}
        Some(status) => wrong.push(format!("the guest command exited {status}")),
        None => wrong.push("the guest command never ended".to_owned()),
    }
    if test.host.is_some() {
        match host_status {
            Some("0") => {}
            Some(status) => wrong.push(format!("the host script: {status}")),
            None => wrong.push("the host script never ran".to_owned()),
        }
    }
    for want in &test.expect {
        let seen = after
            .iter()
            .chain(host_lines)
            .any(|line| line.contains(want.as_str()));
        if !seen {
            wrong.push(format!("missing `{want}`"));
        }
    }
    if wrong.is_empty() {
        println!(
            "{arch}: test-app {app} {}: passed, {} expected lines seen",
            test.name,
            test.expect.len()
        );
        return Ok(());
    }
    let tail: Vec<&str> = lines
        .iter()
        .rev()
        .take(30)
        .rev()
        .map(String::as_str)
        .collect();
    Err(Error::new(format!(
        "{arch}: test-app {app} {}: {}\n  The boot's last lines:\n    {}",
        test.name,
        wrong.join("; "),
        tail.join("\n    ")
    )))
}

#[cfg(test)]
mod tests {
    use super::{NET_START, grants_a_port, judge, script, script_with};
    use crate::paths::Arch;
    use ferrix_pkg::manifest::Test;

    fn row(host: Option<&str>) -> Test {
        Test {
            name: "serves".to_owned(),
            guest: "example --serve &\necho \"example: up\"".to_owned(),
            expect: vec!["example: up".to_owned(), "200 OK".to_owned()],
            profiles: vec!["max".to_owned()],
            arches: Vec::new(),
            memory: None,
            timeout: None,
            host: host.map(str::to_owned),
            forward: Vec::new(),
            rows: None,
            service: None,
        }
    }

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter()
            .map(|line| format!("  1.000 | {line}"))
            .collect()
    }

    #[test]
    fn the_script_names_no_line_of_the_row_literally() {
        let text = script("example", &row(None));
        assert!(!text.contains("app-test: started"), "{text}");
        assert!(!text.contains("app-test: guest exit"), "{text}");
        assert!(
            text.contains("example --serve &\necho \"example: up\"\ns=$?\n"),
            "{text}"
        );
        assert!(text.ends_with("exit 7\n"), "{text}");
        assert!(
            !text.contains("sleep"),
            "no wait without a host script: {text}"
        );
        let hosted = script("example", &row(Some("tests/serves.sh")));
        assert!(
            hosted.contains("while :; do sleep 3600; done\nexit 7\n"),
            "{hosted}"
        );
    }

    #[test]
    fn a_row_passes_on_every_line_after_its_start_and_a_clean_exit() {
        let test = row(Some("tests/serves.sh"));
        let boot = lines(&[
            "kernel: example: up (before the row: does not count)",
            "app-test: started example serves",
            "example: up",
            "app-test: guest exit 0",
        ]);
        let host = vec!["HTTP/1.1 200 OK".to_owned()];
        judge(Arch::X86_64, "example", &test, &boot, &host, Some("0")).expect("it passes");
    }

    #[test]
    fn a_row_fails_on_each_thing_it_lacks() {
        let test = row(Some("tests/serves.sh"));
        let fails = |boot: &[&str], host: &[&str], status: Option<&str>, why: &str| {
            let host: Vec<String> = host.iter().map(|line| (*line).to_owned()).collect();
            let error =
                judge(Arch::X86_64, "example", &test, &lines(boot), &host, status).expect_err(why);
            assert!(
                error.to_string().contains(why),
                "{error} does not say {why}"
            );
        };
        let good = [
            "app-test: started example serves",
            "example: up",
            "app-test: guest exit 0",
        ];
        fails(&good, &[], Some("0"), "missing `200 OK`");
        fails(&good, &["200 OK"], Some("1"), "the host script: 1");
        fails(&good, &["200 OK"], None, "the host script never ran");
        fails(
            &[
                "example: up",
                "app-test: started example serves",
                "app-test: guest exit 0",
            ],
            &["200 OK"],
            Some("0"),
            "missing `example: up`",
        );
        fails(
            &[
                "app-test: started example serves",
                "example: up",
                "app-test: guest exit 2",
            ],
            &["200 OK"],
            Some("0"),
            "the guest command exited 2",
        );
        fails(
            &["app-test: started example serves", "example: up"],
            &["200 OK"],
            Some("0"),
            "the guest command never ended",
        );
        fails(
            &["example: up"],
            &["200 OK"],
            Some("0"),
            "the row never started",
        );
    }

    #[test]
    fn rows_with_a_net_link_get_the_network_start_up_first() {
        assert!(grants_a_port(
            "[[link]]\nfrom = \"zed-one\"\nkind = \"net\"\nname = \"net\"\ntcp = [443]\n"
        ));
        assert!(grants_a_port(
            "[[link]]\nkind=\"net\" # spaced as it may be\n"
        ));
        assert!(!grants_a_port(
            "[[link]]\nkind = \"channel\"\nname = \"net\"\n"
        ));
        assert!(!grants_a_port("# kind = \"net\" said in a comment\n"));
        let networked = script_with("example", &row(None), true);
        let started = networked.find(NET_START).expect("the start-up");
        let command = networked
            .find("example --serve")
            .expect("the row's command");
        assert!(
            started < command,
            "the lease is asked for before the row's command"
        );
        assert!(!script("example", &row(None)).contains("dhcpc"));
    }
}
