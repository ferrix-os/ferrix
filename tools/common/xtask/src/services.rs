//! Native services' rows from the carried apps' manifests (NS-5a,
//! `docs/microkernel/NATIVE-SERVICES-MANIFEST.md` §3). Uncertified: it writes
//! `gen-partitions.py`'s TOML from each `[service]` and refuses only the
//! conflicts the manifests cannot see alone; `check-partitions.py`, separate
//! code, judges the built bytes against the platform's policy, and a build
//! that puts a description in an image fails on its refusal.
//!
//! An image build marks its apps' rows with [`marked`]: a file at [`MARK`]
//! among the image's files. The initramfs takes the mark out and writes the
//! description from it ([`described`]), so every image, whatever builds it,
//! goes the one way.

use std::fmt::Write as _;
use std::path::Path;

use ferrix_pkg::manifest::Recipe;
use ferrix_pkg::service::{ImageKind, Protocol, Service};

use crate::{Error, Result, native, paths, ports};

/// Where an image build leaves its apps' service rows for the initramfs: never
/// archived.
pub(crate) const MARK: &str = ".xtask/service-rows.toml";

/// The mark of rows made from a test's service file (`[[test]] service`, NATIVE-SERVICES-MANIFEST
/// §7, ledger 11776 D1): only `test-app` makes it, and every other image build refuses it.
pub(crate) const TEST_MARK: &str = ".xtask/service-rows-test.toml";

/// Whether this run is `test-app`'s, the one image build that may carry a test's rows (D1).
static TEST_ROWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Say that this run is `test-app`'s: its image may carry a test's rows. No other caller.
pub(crate) fn allow_test_rows() {
    TEST_ROWS.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The platform's policy every description with a service row is judged by.
pub(crate) const POLICY: &str = "tools/common/data/service-policy.toml";

/// The TPM service's row (`docs/microkernel/TPM-SEALED-KEYS.md` §4), the platform's: in an
/// image whose apps ask a `[[service.tpm]]`, before every app's rows, its image `tpmd`.
pub(crate) const TPM_ROW: &str = "[[partition]]\nname = \"tpmd\"\nimage = \"sbin/tpmd\"\nrole = \"tpm\"\nrestarts = 0\n\
[[partition.devices]]\nkind = \"tpm\"\n\n";

/// The name of a unit's `tpm` link to `slot`, which the unit finds its end by: `tpm0` to
/// `tpm7`.
pub(crate) fn tpm_link_name(slot: u8) -> String {
    format!("tpm{slot}")
}

/// The machine's own partition (`docs/microkernel/FIRST-PROCESS.md` §3.6): Linux, and all the
/// memory that is left.
pub(crate) const MACHINE_ROW: &str = "[[partition]]\nname = \"linuxd\"\nimage = \"sbin/linuxd\"\nrole = \"machine\"\n\
reserve_pages = 0\n\n";

/// The file server's row, in every `fs=server` image.
const SERVER_ROW: &str =
    "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n";

/// The platform's rows, first in every description a build writes for an image: the machine's
/// own partition and, under `fs=server`, the file server. Their images are laid out under
/// `root`, where the generator and the checker read them.
pub(crate) fn platform_rows(root: &Path, natives: &[native::Built]) -> Result<String> {
    let lay = |name: &str| {
        let built = natives
            .iter()
            .find(|built| built.name == name)
            .ok_or_else(|| Error::new(format!("a description's row for {name}, and none built")))?;
        write_under(root, &format!("sbin/{name}"), &built.bytes)
    };
    lay("linuxd")?;
    let machine = if native::ninit_is_asked() {
        lay("ninit")?;
        MACHINE_ROW.replace("sbin/linuxd", "sbin/ninit")
    } else {
        MACHINE_ROW.to_owned()
    };
    if crate::flags::this_run()?.value("fs") != Some("server") {
        return Ok(machine);
    }
    lay("btrfsd")?;
    Ok(format!("{machine}{SERVER_ROW}"))
}

/// The rows and links of `apps`' services, in `gen-partitions.py`'s form, or
/// `None` when none is a service. Each app's units in manifest order, the
/// apps in name order.
///
/// # Errors
///
/// A conflict between apps: one port, or overlapping ranges, asked by two;
/// more ports than a unit's network link holds. A `[[service.tpm]]` brings the
/// TPM row ([`TPM_ROW`]) first and a `tpm` link from its unit to it, named
/// [`tpm_link_name`].
pub(crate) fn rows(apps: &[&Recipe]) -> Result<Option<String>> {
    rows_of(
        apps.iter()
            .filter_map(|recipe| Some((recipe.package.name.as_str(), recipe.service.as_ref()?)))
            .collect(),
    )
}

/// [`rows`], of named services.
fn rows_of(mut services: Vec<(&str, &Service)>) -> Result<Option<String>> {
    if services.is_empty() {
        return Ok(None);
    }
    services.sort_by_key(|(name, _)| *name);
    no_port_across(&services)?;
    let mut text = String::new();
    let mut links = String::new();
    for (app, service) in &services {
        for unit in &service.units {
            write_unit(&mut text, app, service, unit)?;
            write_net(&mut links, app, service, &unit.name)?;
        }
        for link in &service.links {
            let _ = write!(
                links,
                "[[link]]\nfrom = \"{app}-{}\"\nto = \"{app}-{}\"\nkind = \"channel\"\nname = \"{}\"\n\n",
                link.from, link.to, link.name
            );
        }
        if let Some(unit) = &service.reads_log {
            let _ = write!(
                links,
                "[[link]]\nfrom = \"{app}-{unit}\"\nkind = \"log\"\nname = \"kernel-log\"\n\n"
            );
        }
        for tpm in &service.tpm {
            let _ = write!(
                links,
                "[[link]]\nfrom = \"{app}-{}\"\nto = \"tpmd\"\nkind = \"tpm\"\nname = \"{}\"\nslot = {}\n\n",
                tpm.unit,
                tpm_link_name(tpm.slot),
                tpm.slot
            );
        }
    }
    let tpm = services.iter().any(|(_, service)| !service.tpm.is_empty());
    Ok(Some(
        if tpm { TPM_ROW } else { "" }.to_owned() + &text + &links,
    ))
}

/// One unit's row.
fn write_unit(
    text: &mut String,
    app: &str,
    service: &Service,
    unit: &ferrix_pkg::service::Unit,
) -> Result<()> {
    let _ = write!(
        text,
        "[[partition]]\nname = \"{app}-{}\"\nimage = \"{}\"\nrole = \"service\"\napp = \"{app}\"\n\
         reserve_pages = {}\nlimit_bytes = {}\nrestarts = {}\nlog_rate = {}\n",
        unit.name,
        unit.image,
        unit.promise / 4096,
        unit.limit,
        service.restarts,
        service.log_rate.unwrap_or(0),
    );
    let handed: Vec<String> = unit
        .handed
        .iter()
        .map(|name| {
            let image = service
                .images
                .iter()
                .find(|image| &image.name == name)
                .ok_or_else(|| Error::new(format!("{app}: handed `{name}` is no image")))?;
            let kind = match image.kind {
                ImageKind::Image => "image",
                ImageKind::Data => "data",
                ImageKind::Public => "public",
            };
            Ok(format!(
                "{{ path = \"{}\", kind = \"{kind}\" }}",
                image.file
            ))
        })
        .collect::<Result<_>>()?;
    if !handed.is_empty() {
        let _ = writeln!(text, "handed = [{}]", handed.join(", "));
    }
    text.push('\n');
    Ok(())
}

/// One unit's network link, if it has ports: single ports and ranges, as many
/// as the link holds (16 of each protocol, 4 ranges).
fn write_net(links: &mut String, app: &str, service: &Service, unit: &str) -> Result<()> {
    let ports: Vec<_> = service
        .ports
        .iter()
        .filter(|port| port.unit == unit)
        .collect();
    if ports.is_empty() {
        return Ok(());
    }
    let singles = |protocol: Protocol| -> Vec<String> {
        ports
            .iter()
            .filter(|port| port.protocol == protocol && port.first == port.last)
            .map(|port| port.first.to_string())
            .collect()
    };
    let (tcp, udp) = (singles(Protocol::Tcp), singles(Protocol::Udp));
    let ranges: Vec<String> = ports
        .iter()
        .filter(|port| port.first != port.last)
        .map(|port| {
            let protocol = if port.protocol == Protocol::Tcp {
                "tcp"
            } else {
                "udp"
            };
            format!(
                "{{ protocol = \"{protocol}\", first = {}, last = {} }}",
                port.first, port.last
            )
        })
        .collect();
    if tcp.len() > 16 || udp.len() > 16 || ranges.len() > 4 {
        return Err(Error::new(format!(
            "{app}: `{unit}` asks {} TCP ports, {} UDP ports and {} ranges, and its network link holds 16, 16 and 4",
            tcp.len(),
            udp.len(),
            ranges.len()
        )));
    }
    let _ = write!(
        links,
        "[[link]]\nfrom = \"{app}-{unit}\"\nkind = \"net\"\nname = \"net\"\ntcp = [{}]\nudp = [{}]\nranges = [{}]\n\n",
        tcp.join(", "),
        udp.join(", "),
        ranges.join(", ")
    );
    Ok(())
}

/// No port of one protocol asked by two apps (within one app the manifest's
/// reader refuses it).
fn no_port_across(services: &[(&str, &Service)]) -> Result<()> {
    for (index, (app, service)) in services.iter().enumerate() {
        for (other_app, other) in services.iter().take(index) {
            for port in &service.ports {
                if let Some(met) = other.ports.iter().find(|met| {
                    met.protocol == port.protocol
                        && met.first <= port.last
                        && port.first <= met.last
                }) {
                    return Err(Error::new(format!(
                        "{app}'s {}-{} meets {other_app}'s {}-{}: one port is asked by two services",
                        port.first, port.last, met.first, met.last
                    )));
                }
            }
        }
    }
    Ok(())
}

/// The mark for `apps`' rows among an image's files, when the profile is
/// `personality=user` and one of them is a service; nothing otherwise.
///
/// # Errors
///
/// [`rows`]'s.
pub(crate) fn marked(apps: &[&Recipe]) -> Result<Option<ports::File>> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Ok(None);
    }
    Ok(rows(apps)?.map(|text| ports::File {
        path: MARK.to_owned(),
        mode: 0o644,
        content: ports::Content::Bytes(text.into_bytes()),
    }))
}

/// The mark for `apps`' rows in a test's image, `app`'s service replaced by its test's service
/// file (`[[test]] service`): [`TEST_MARK`], which only `test-app`'s run may carry (D1).
///
/// # Errors
///
/// [`rows`]'s.
pub(crate) fn marked_for_test(
    apps: &[&Recipe],
    app: &str,
    test: &Service,
) -> Result<Option<ports::File>> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Ok(None);
    }
    let mut services: Vec<(&str, &Service)> = apps
        .iter()
        .filter(|recipe| recipe.package.name != app)
        .filter_map(|recipe| Some((recipe.package.name.as_str(), recipe.service.as_ref()?)))
        .collect();
    services.push((app, test));
    Ok(rows_of(services)?.map(|text| ports::File {
        path: TEST_MARK.to_owned(),
        mode: 0o644,
        content: ports::Content::Bytes(text.into_bytes()),
    }))
}

/// The rows an image's files mark, and whether a test's service file made them; the marks
/// taken out of the files. A test's rows are refused outside `test-app`'s run (D1) and under
/// a profile that carries a claim (D5); two marks are refused.
///
/// # Errors
///
/// Those refusals.
pub(crate) fn take_mark(files: &[ports::File]) -> Result<Option<(String, bool, Vec<ports::File>)>> {
    let claim = crate::flags::this_run()?.level != "none";
    judge_marks(
        files,
        TEST_ROWS.load(std::sync::atomic::Ordering::Relaxed),
        claim,
    )
}

/// [`take_mark`], given whether a test's rows are allowed and whether the profile carries a
/// claim.
fn judge_marks(
    files: &[ports::File],
    test_allowed: bool,
    claim: bool,
) -> Result<Option<(String, bool, Vec<ports::File>)>> {
    let marks: Vec<&ports::File> = files
        .iter()
        .filter(|file| file.path == MARK || file.path == TEST_MARK)
        .collect();
    let [mark] = marks.as_slice() else {
        if marks.is_empty() {
            return Ok(None);
        }
        return Err(Error::new(
            "an image with two marks of service rows: one source of rows",
        ));
    };
    let from_test = mark.path == TEST_MARK;
    if from_test && !test_allowed {
        return Err(Error::new(
            "rows made from a test's service file in an image test-app does not build (NATIVE-SERVICES-MANIFEST §7, D1)",
        ));
    }
    if from_test && claim {
        return Err(Error::new(
            "rows made from a test's service file under a profile that carries a claim (D5)",
        ));
    }
    let ports::Content::Bytes(rows) = &mark.content else {
        return Err(Error::new("the service rows' mark is bytes"));
    };
    let kept = files
        .iter()
        .filter(|file| file.path != MARK && file.path != TEST_MARK)
        .cloned()
        .collect();
    Ok(Some((
        String::from_utf8_lossy(rows).into_owned(),
        from_test,
        kept,
    )))
}

/// The description of an image whose files carry [`MARK`]: the platform's rows
/// ([`platform_rows`]) and the marked ones, written by
/// `gen-partitions.py` over the image's own files and judged by
/// `check-partitions.py` against the policy, which renders it beside the
/// build. A profile that carries a claim gets `--claim`: no service row
/// without a grants file (T3). The image is not built if the checker refuses.
///
/// # Errors
///
/// The generator's or the checker's refusal, or a file that cannot be laid
/// out.
pub(crate) fn described(
    marked: &str,
    from_test: bool,
    files: &[ports::File],
    natives: &[native::Built],
) -> Result<ports::File> {
    let flags = crate::flags::this_run()?;
    let root = paths::target_dir().join("service-description");
    let _ = std::fs::remove_dir_all(&root);
    for file in files {
        if let ports::Content::Bytes(bytes) = &file.content {
            write_under(&root, &file.path, bytes)?;
        }
    }
    let platform = platform_rows(&root, natives)?;
    if marked.starts_with(TPM_ROW) {
        let tpmd = natives
            .iter()
            .find(|built| built.name == "tpmd")
            .ok_or_else(|| Error::new("an app asks [[service.tpm]] and no tpmd was built"))?;
        write_under(&root, "sbin/tpmd", &tpmd.bytes)?;
    }
    let toml = root.join("partitions.toml");
    std::fs::write(&toml, format!("{platform}{marked}")).map_err(|e| Error::new(e.to_string()))?;
    let out = root.join("partitions");
    let rendered = paths::target_dir().join("description.txt");
    let (toml, root_text, out_text, rendered_text) = (
        toml.display().to_string(),
        root.display().to_string(),
        out.display().to_string(),
        rendered.display().to_string(),
    );
    crate::check::python_with(
        "tools/common/gen/gen-partitions.py",
        &[toml.as_str(), root_text.as_str(), out_text.as_str()],
    )?;
    // BUILD-FLAGS.md rule 5: a named profile at a level other than `none` carries a claim.
    let claim = flags.level != "none";
    let mut checker = vec![
        out_text.as_str(),
        root_text.as_str(),
        "--policy",
        POLICY,
        "--render",
        rendered_text.as_str(),
    ];
    if claim {
        checker.push("--claim");
    }
    if from_test {
        checker.push("--from-test");
    }
    crate::check::python_with("tools/common/check/check-partitions.py", &checker)?;
    println!("  services: the description is rendered at {rendered_text}");
    Ok(ports::File {
        path: "etc/ferrix/partitions".to_owned(),
        mode: 0o644,
        content: ports::Content::Bytes(std::fs::read(&out).map_err(|e| Error::new(e.to_string()))?),
    })
}

/// The app's own rendering of its service rows (NATIVE-SERVICES-MANIFEST.md §6, T4): the
/// rows its manifest makes alone, judged against the policy and rendered by the checker with
/// the images' digests left out, over a placeholder of every file the package installs. Its
/// digests are not its bytes', so it changes only when the rows do.
///
/// # Errors
///
/// The generator's or the checker's refusal.
pub(crate) fn rendering(name: &str, recipe: &Recipe) -> Result<Option<String>> {
    let Some(rows) = rows(&[recipe])? else {
        return Ok(None);
    };
    let root = paths::target_dir().join("service-render").join(name);
    let _ = std::fs::remove_dir_all(&root);
    for file in recipe.files.iter().filter(|file| !file.tree) {
        write_under(
            &root,
            &file.to,
            b"a placeholder: a rendering names no digest\n",
        )?;
    }
    // The TPM row's image is the platform's, not the package's: a placeholder too.
    if rows.starts_with(TPM_ROW) {
        write_under(
            &root,
            "sbin/tpmd",
            b"a placeholder: a rendering names no digest\n",
        )?;
    }
    let toml = root.join("partitions.toml");
    std::fs::write(&toml, rows).map_err(|e| Error::new(e.to_string()))?;
    let out = root.join("partitions");
    let rendered = root.join("services.txt");
    let (toml, root_text, out_text, rendered_text) = (
        toml.display().to_string(),
        root.display().to_string(),
        out.display().to_string(),
        rendered.display().to_string(),
    );
    crate::check::python_with(
        "tools/common/gen/gen-partitions.py",
        &[toml.as_str(), root_text.as_str(), out_text.as_str()],
    )?;
    crate::check::python_with(
        "tools/common/check/check-partitions.py",
        &[
            out_text.as_str(),
            root_text.as_str(),
            "--policy",
            POLICY,
            "--render",
            rendered_text.as_str(),
            "--no-digests",
        ],
    )?;
    std::fs::read_to_string(&rendered)
        .map(Some)
        .map_err(|e| Error::new(e.to_string()))
}

/// An app with a `[service]` keeps its rendering current in its folder, `services.txt`
/// (T4, kept in the apps repository: this repository names no app); one with none has
/// none.
///
/// # Errors
///
/// A rendering missing, stale or left over, naming the file to write.
pub(crate) fn rendering_current(name: &str, dir: &Path, recipe: &Recipe) -> Result<()> {
    let kept = dir.join("services.txt");
    let held = std::fs::read_to_string(&kept).ok();
    match (rendering(name, recipe)?, held) {
        (None, None) => Ok(()),
        (None, Some(_)) => Err(Error::new(format!(
            "{}: a rendering of service rows, and the app has no [service]",
            kept.display()
        ))),
        (Some(now), held) if held.as_deref() == Some(now.as_str()) => Ok(()),
        (Some(_), _) => Err(Error::new(format!(
            "{} is not the rendering of the app's [service]: copy {} there",
            kept.display(),
            paths::target_dir()
                .join("service-render")
                .join(name)
                .join("services.txt")
                .display()
        ))),
    }
}

/// Write `bytes` at `path` under `root`, making its directories.
pub(crate) fn write_under(root: &Path, path: &str, bytes: &[u8]) -> Result<()> {
    let at = root.join(path);
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| Error::new(format!("{}: {error}", parent.display())))?;
    }
    std::fs::write(&at, bytes).map_err(|error| Error::new(format!("{}: {error}", at.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(name: &str, service: &str) -> Recipe {
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\ndescription = \"A service.\"\nlicense = \"MIT\"\n\
             abi = \"native\"\narches = [\"x86_64\"]\n\n[[package.files]]\nfrom = \"unit\"\nto = \"sbin/{name}\"\nmode = \"755\"\n\n\
             [service]\nrestart = \"never\"\n\n[[service.unit]]\nname = \"one\"\nimage = \"sbin/{name}\"\npromise = \"64KiB\"\nlimit = \"1MiB\"\n\n{service}"
        );
        ferrix_pkg::manifest::recipe(&text).unwrap()
    }

    /// The rows of two apps: each its own, a port and a range on one, in name order.
    #[test]
    fn rows_are_each_apps_in_name_order() {
        let zed = recipe(
            "zed",
            "[[service.port]]\nunit = \"one\"\nprotocol = \"tcp\"\nport = \"443\"\n\n[[service.port]]\nunit = \"one\"\nprotocol = \"udp\"\nports = \"61000-61009\"\n",
        );
        let ant = recipe("ant", "");
        let text = rows(&[&zed, &ant]).unwrap().unwrap();
        let ant_at = text.find("name = \"ant-one\"").unwrap();
        let zed_at = text.find("name = \"zed-one\"").unwrap();
        assert!(ant_at < zed_at, "{text}");
        assert!(
            text.contains(
                "reserve_pages = 16\nlimit_bytes = 1048576\nrestarts = 0\nlog_rate = 0\n"
            ),
            "{text}"
        );
        assert!(text.contains("from = \"zed-one\"\nkind = \"net\"\nname = \"net\"\ntcp = [443]\nudp = []\nranges = [{ protocol = \"udp\", first = 61000, last = 61009 }]"), "{text}");
        assert!(rows(&[]).unwrap().is_none());
    }

    /// One port asked by two apps is refused; removing the refusal fails this test.
    #[test]
    fn a_port_asked_by_two_apps_is_refused() {
        let one = recipe(
            "one",
            "[[service.port]]\nunit = \"one\"\nprotocol = \"tcp\"\nport = \"8080\"\n",
        );
        let two = recipe(
            "two",
            "[[service.port]]\nunit = \"one\"\nprotocol = \"tcp\"\nports = \"8000-8100\"\n",
        );
        let error = rows(&[&one, &two]).unwrap_err().to_string();
        assert!(
            error.contains("one port is asked by two services"),
            "{error}"
        );
    }

    /// A `[[service.tpm]]` brings the TPM row first and a `tpm` link from its unit to it,
    /// named by its slot; an image whose apps ask none has no TPM row.
    #[test]
    fn a_tpm_link_brings_the_tpm_row_and_its_link() {
        let one = recipe("one", "[[service.tpm]]\nunit = \"one\"\nslot = \"2\"\n");
        let two = recipe("two", "");
        let text = rows(&[&two, &one]).unwrap().unwrap();
        assert!(text.starts_with(TPM_ROW), "{text}");
        assert_eq!(text.matches("role = \"tpm\"").count(), 1, "{text}");
        assert!(
            text.contains("[[link]]\nfrom = \"one-one\"\nto = \"tpmd\"\nkind = \"tpm\"\nname = \"tpm2\"\nslot = 2\n"),
            "{text}"
        );
        let text = rows(&[&two]).unwrap().unwrap();
        assert!(!text.contains("tpmd"), "{text}");
    }

    fn mark(path: &str) -> ports::File {
        ports::File {
            path: path.to_owned(),
            mode: 0o644,
            content: ports::Content::Bytes(b"[[partition]]\n".to_vec()),
        }
    }

    /// A test's rows outside test-app's run are refused (D1), and under a claim (D5); removing
    /// either refusal fails this test.
    #[test]
    fn a_tests_rows_are_test_apps_alone() {
        let test = [mark(TEST_MARK)];
        let error = judge_marks(&test, false, false).unwrap_err().to_string();
        assert!(error.contains("test-app does not build"), "{error}");
        let error = judge_marks(&test, true, true).unwrap_err().to_string();
        assert!(error.contains("carries a claim"), "{error}");
        let (_, from_test, kept) = judge_marks(&test, true, false).unwrap().unwrap();
        assert!(from_test && kept.is_empty());
        let (_, from_test, _) = judge_marks(&[mark(MARK)], false, true).unwrap().unwrap();
        assert!(!from_test);
        assert!(judge_marks(&[mark(MARK), mark(TEST_MARK)], true, false).is_err());
    }

    /// A unit's ports past its network link's are refused.
    #[test]
    fn a_link_holds_four_ranges() {
        let ranges: String = (0..5)
            .map(|index| {
                format!(
                    "[[service.port]]\nunit = \"one\"\nprotocol = \"tcp\"\nports = \"{}-{}\"\n\n",
                    61000 + index * 10,
                    61005 + index * 10
                )
            })
            .collect();
        let error = rows(&[&recipe("one", &ranges)]).unwrap_err().to_string();
        assert!(error.contains("holds 16, 16 and 4"), "{error}");
    }
}
