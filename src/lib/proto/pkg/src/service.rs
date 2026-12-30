//! An app's native service: the `[service]` tables of its `app.toml`, the
//! MVP subset of `docs/microkernel/NATIVE-SERVICES-MANIFEST.md` §2 (NS-5a),
//! read strictly. Every key is known, every number a string with its unit,
//! every name and reference within the app, every count within the
//! description's format; the keys NS-5b owns are refused by name. What the
//! platform's policy allows is not decided here: the checker judges that on
//! the built bytes, and this reader is a QM check before it.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::manifest::{Error, FileSpec, is_safe_path, known_keys, refuse};
use crate::toml::{Document, Table, Value};

/// The most units one service has: the description's partitions.
pub const MOST_UNITS: usize = 16;
/// The most images one unit is handed: the description's.
pub const MOST_HANDED: usize = 4;
/// The most restarts a service asks: the description's.
pub const MOST_RESTARTS: u32 = 1000;
/// The most debug-log rate a service asks, bytes a second (NS-12).
pub const MOST_LOG_RATE: u32 = 2048;
/// The longest row name, `<app>-<unit>`: the description's 32-byte field and
/// its NUL.
pub const LONGEST_ROW: usize = 31;
/// The longest unit name.
pub const LONGEST_UNIT: usize = 15;
/// The most a unit's promise or limit may be: the description's 1 GiB.
pub const MOST_BYTES: u64 = 1 << 30;

/// `[service]` and its arrays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// `restart`: how many times the whole service starts again, zero for
    /// `"never"`.
    pub restarts: u32,
    /// `log-rate`: its debug-log rate in bytes a second, `None` for the
    /// default.
    pub log_rate: Option<u32>,
    /// `[[service.unit]]`, in order: the rows, in the order they start.
    pub units: Vec<Unit>,
    /// `[[service.image]]`.
    pub images: Vec<Image>,
    /// `[[service.port]]`.
    pub ports: Vec<Port>,
    /// `[[service.link]]`: channels between two of its units.
    pub links: Vec<Link>,
    /// `[[service.tpm]]`: a unit's slot at the TPM service (NS-13).
    pub tpm: Vec<Tpm>,
    /// `[service] reads-log`: the unit that reads the kernel log, if one does.
    pub reads_log: Option<String>,
}

/// `[[service.unit]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Its name, unique in the app.
    pub name: String,
    /// The package's file it runs.
    pub image: String,
    /// Its promise in bytes, a whole number of pages.
    pub promise: u64,
    /// Its job's limit in bytes.
    pub limit: u64,
    /// The `[[service.image]]` names handed to it, sealed.
    pub handed: Vec<String>,
}

/// What a handed file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    /// A sealed executable.
    Image,
    /// Sealed, read-only, never executable, its digest in the row (11576 M2).
    Data,
    /// A public file, no digest (TPM-SEALED-KEYS' certificate).
    Public,
}

/// `[[service.image]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Its name, unique in the app.
    pub name: String,
    /// The package's file it is.
    pub file: String,
    /// Its kind.
    pub kind: ImageKind,
}

/// `[[service.port]]`'s protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

/// `[[service.port]]`: one port, or one fixed range, declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The unit it is steered to.
    pub unit: String,
    /// Its protocol.
    pub protocol: Protocol,
    /// The first port.
    pub first: u16,
    /// The last port, `first` for one.
    pub last: u16,
}

/// `[[service.link]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The unit that holds its first end.
    pub from: String,
    /// The unit that holds the other.
    pub to: String,
    /// Its name, unique in the app.
    pub name: String,
}

/// `[[service.tpm]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tpm {
    /// The unit that is the TPM service's client.
    pub unit: String,
    /// Its sealed slot, 0 to 7.
    pub slot: u8,
}

/// The tables NS-5b owns, refused by name until it comes.
const LATER: [&str; 1] = ["service.grant"];

/// Whether `name` is a table this reader takes: the caller's `known_tables`
/// asks.
#[must_use]
pub fn is_table(name: &str, array: bool) -> bool {
    matches!(
        (name, array),
        ("service", false)
            | (
                "service.unit" | "service.image" | "service.port" | "service.link" | "service.tpm",
                true,
            )
    )
}

/// Read `[service]` and its arrays, if the app has them. `app` is the
/// package's name, `files` what it installs.
///
/// # Errors
///
/// Any key, value, name or reference §2 does not allow.
pub fn read(document: &Document, app: &str, files: &[FileSpec]) -> Result<Option<Service>, Error> {
    if let Some(later) = document
        .tables
        .iter()
        .find(|table| LATER.contains(&table.name.as_str()))
    {
        return refuse(format!(
            "line {}: [[{}]] is NS-5b's, not built yet (NATIVE-SERVICES-MANIFEST.md §1)",
            later.line, later.name
        ));
    }
    let Some(table) = document.table("service") else {
        if is_table_used(document) {
            return refuse("a [[service.*]] table without [service]".to_owned());
        }
        return Ok(None);
    };
    later_keys(table, &["level", "window"])?;
    known_keys(table, &["restart", "log-rate", "reads-log"])?;
    let restarts = restart(text(table, "restart")?.as_str())?;
    let log_rate = match optional(table, "log-rate")? {
        None => None,
        Some(rate) => Some(log_rate(&rate)?),
    };
    let images = document
        .array("service.image")
        .map(|table| read_image(table, files))
        .collect::<Result<Vec<_>, _>>()?;
    no_name_twice(
        "[[service.image]]",
        images.iter().map(|image| image.name.as_str()),
    )?;
    let units = document
        .array("service.unit")
        .map(|table| read_unit(table, app, files, &images))
        .collect::<Result<Vec<_>, _>>()?;
    if units.is_empty() || units.len() > MOST_UNITS {
        return refuse(format!(
            "[[service.unit]]: {} units, and a service has 1 to {MOST_UNITS}",
            units.len()
        ));
    }
    no_name_twice(
        "[[service.unit]]",
        units.iter().map(|unit| unit.name.as_str()),
    )?;
    let unit_names: Vec<&str> = units.iter().map(|unit| unit.name.as_str()).collect();
    let reads_log = match optional(table, "reads-log")? {
        None => None,
        Some(_) => Some(known_unit(table, "reads-log", &unit_names)?),
    };
    let ports = document
        .array("service.port")
        .map(|table| read_port(table, &unit_names))
        .collect::<Result<Vec<_>, _>>()?;
    no_port_twice(&ports)?;
    let links = document
        .array("service.link")
        .map(|table| read_link(table, &unit_names))
        .collect::<Result<Vec<_>, _>>()?;
    no_name_twice(
        "[[service.link]]",
        links.iter().map(|link| link.name.as_str()),
    )?;
    let tpm = document
        .array("service.tpm")
        .map(|table| read_tpm(table, &unit_names))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(twice) = tpm
        .iter()
        .enumerate()
        .find(|(index, one)| tpm.iter().take(*index).any(|other| other.slot == one.slot))
    {
        return refuse(format!("[[service.tpm]] slot: {} twice", twice.1.slot));
    }
    Ok(Some(Service {
        restarts,
        log_rate,
        units,
        images,
        ports,
        links,
        tpm,
        reads_log,
    }))
}

/// A test's service file (`[[test]] service`, NATIVE-SERVICES-MANIFEST.md §7):
/// `[service]` tables in the manifest's own form and nothing else, read as an
/// app's are, against the app's name and installed files.
///
/// # Errors
///
/// Text that is not the TOML subset, a table that is not a `[service]` one,
/// no `[service]`, and every refusal of [`read`].
pub fn read_test_file(text: &str, app: &str, files: &[FileSpec]) -> Result<Service, Error> {
    let document = crate::toml::parse(text)?;
    if let Some(other) = document.tables.iter().find(|table| {
        !is_table(&table.name, table.array) && !(table.name.is_empty() && table.entries.is_empty())
    }) {
        return refuse(format!(
            "line {}: `{}` is not a table of a test's service file",
            other.line, other.name
        ));
    }
    read(&document, app, files)?
        .ok_or_else(|| Error("a test's service file without [service]".to_owned()))
}

/// Whether any `[[service.*]]` array is there.
fn is_table_used(document: &Document) -> bool {
    document
        .tables
        .iter()
        .any(|table| table.name.starts_with("service."))
}

/// Refuse a key NS-5b owns, by name.
fn later_keys(table: &Table, later: &[&str]) -> Result<(), Error> {
    match later.iter().find(|key| table.get(key).is_some()) {
        Some(key) => refuse(format!(
            "line {}: [{}] {key} is NS-5b's, not built yet (NATIVE-SERVICES-MANIFEST.md §1)",
            table.line, table.name
        )),
        None => Ok(()),
    }
}

fn read_unit(
    table: &Table,
    app: &str,
    files: &[FileSpec],
    images: &[Image],
) -> Result<Unit, Error> {
    later_keys(table, &["order", "restart", "level"])?;
    known_keys(table, &["name", "image", "promise", "limit", "handed"])?;
    let name = text(table, "name")?;
    if !is_unit_name(&name) {
        return refuse(format!(
            "[[service.unit]] name: `{name}` is not 1 to {LONGEST_UNIT} of a-z, 0-9 and -"
        ));
    }
    if app.len() + 1 + name.len() > LONGEST_ROW {
        return refuse(format!(
            "[[service.unit]] `{name}`: its row `{app}-{name}` is past {LONGEST_ROW} bytes"
        ));
    }
    let image = text(table, "image")?;
    let Some(file) = files.iter().find(|file| file.to == image) else {
        return refuse(format!(
            "[[service.unit]] `{name}` image: `{image}` is no file the package installs"
        ));
    };
    if file.tree || file.mode & 0o111 == 0 {
        return refuse(format!(
            "[[service.unit]] `{name}` image: `{image}` is not installed as a program"
        ));
    }
    let promise = bytes(&text(table, "promise")?, &name, "promise")?;
    let limit = bytes(&text(table, "limit")?, &name, "limit")?;
    if promise % 4096 != 0 || promise > limit || limit == 0 {
        return refuse(format!(
            "[[service.unit]] `{name}`: a promise of {promise} bytes and a limit of {limit}: the promise is whole pages, at most the limit, and the limit not zero"
        ));
    }
    let handed = match table.get("handed") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => {
            return refuse(format!(
                "[[service.unit]] `{name}` handed: an array of strings"
            ));
        }
    };
    if handed.len() > MOST_HANDED {
        return refuse(format!(
            "[[service.unit]] `{name}` handed: {} images, and a unit is handed at most {MOST_HANDED}",
            handed.len()
        ));
    }
    no_name_twice("handed", handed.iter().map(String::as_str))?;
    if let Some(unknown) = handed
        .iter()
        .find(|handed| !images.iter().any(|image| &image.name == *handed))
    {
        return refuse(format!(
            "[[service.unit]] `{name}` handed: `{unknown}` is no [[service.image]]"
        ));
    }
    Ok(Unit {
        name,
        image,
        promise,
        limit,
        handed,
    })
}

fn read_image(table: &Table, files: &[FileSpec]) -> Result<Image, Error> {
    known_keys(table, &["name", "file", "kind"])?;
    let name = text(table, "name")?;
    if !is_unit_name(&name) {
        return refuse(format!(
            "[[service.image]] name: `{name}` is not 1 to {LONGEST_UNIT} of a-z, 0-9 and -"
        ));
    }
    let file = text(table, "file")?;
    if !is_safe_path(&file) || !files.iter().any(|spec| spec.to == file && !spec.tree) {
        return refuse(format!(
            "[[service.image]] `{name}` file: `{file}` is no file the package installs"
        ));
    }
    let kind = match text(table, "kind")?.as_str() {
        "image" => ImageKind::Image,
        "data" => ImageKind::Data,
        "public" => ImageKind::Public,
        other => {
            return refuse(format!(
                "[[service.image]] `{name}` kind: `{other}` is not image, data or public"
            ));
        }
    };
    Ok(Image { name, file, kind })
}

fn read_port(table: &Table, units: &[&str]) -> Result<Port, Error> {
    later_keys(table, &["ephemeral"])?;
    known_keys(table, &["unit", "protocol", "port", "ports"])?;
    let unit = known_unit(table, "unit", units)?;
    let protocol = match text(table, "protocol")?.as_str() {
        "tcp" => Protocol::Tcp,
        "udp" => Protocol::Udp,
        other => {
            return refuse(format!(
                "[[service.port]] protocol: `{other}` is not tcp or udp"
            ));
        }
    };
    let (first, last) = match (optional(table, "port")?, optional(table, "ports")?) {
        (Some(one), None) => {
            let port = port_number(&one)?;
            (port, port)
        }
        (None, Some(range)) => {
            let Some((first, last)) = range.split_once('-') else {
                return refuse(format!(
                    "[[service.port]] ports: `{range}` is not FIRST-LAST"
                ));
            };
            let (first, last) = (port_number(first)?, port_number(last)?);
            if first > last {
                return refuse(format!("[[service.port]] ports: `{range}` runs backwards"));
            }
            (first, last)
        }
        _ => {
            return refuse(format!(
                "line {}: [[service.port]] has one of `port` and `ports`",
                table.line
            ));
        }
    };
    Ok(Port {
        unit,
        protocol,
        first,
        last,
    })
}

fn read_link(table: &Table, units: &[&str]) -> Result<Link, Error> {
    known_keys(table, &["from", "to", "name"])?;
    let from = known_unit(table, "from", units)?;
    let to = known_unit(table, "to", units)?;
    let name = text(table, "name")?;
    if from == to || !is_unit_name(&name) {
        return refuse(format!(
            "[[service.link]] `{name}`: a link joins two units, and is named 1 to {LONGEST_UNIT} of a-z, 0-9 and -"
        ));
    }
    Ok(Link { from, to, name })
}

fn read_tpm(table: &Table, units: &[&str]) -> Result<Tpm, Error> {
    known_keys(table, &["unit", "slot"])?;
    let unit = known_unit(table, "unit", units)?;
    let slot = text(table, "slot")?;
    match is_digits(&slot).then(|| slot.parse::<u8>()) {
        Some(Ok(number)) if number <= 7 => Ok(Tpm { unit, slot: number }),
        _ => refuse(format!("[[service.tpm]] slot: `{slot}` is not 0 to 7")),
    }
}

/// `restart`: `"never"` or `"up-to N"`.
fn restart(text: &str) -> Result<u32, Error> {
    if text == "never" {
        return Ok(0);
    }
    match text
        .strip_prefix("up-to ")
        .filter(|count| is_digits(count))
        .map(str::parse::<u32>)
    {
        Some(Ok(count)) if (1..=MOST_RESTARTS).contains(&count) => Ok(count),
        _ => refuse(format!(
            "[service] restart: `{text}` is not never or up-to 1 to {MOST_RESTARTS}"
        )),
    }
}

/// `log-rate`: bytes a second, 1 to [`MOST_LOG_RATE`].
fn log_rate(text: &str) -> Result<u32, Error> {
    match is_digits(text).then(|| text.parse::<u32>()) {
        Some(Ok(rate)) if (1..=MOST_LOG_RATE).contains(&rate) => Ok(rate),
        _ => refuse(format!(
            "[service] log-rate: `{text}` is not 1 to {MOST_LOG_RATE}"
        )),
    }
}

/// A size with its unit: `"64MiB"`, `"512KiB"`, `"1GiB"`.
fn bytes(text: &str, unit: &str, key: &str) -> Result<u64, Error> {
    let scaled = [("KiB", 1_u64 << 10), ("MiB", 1 << 20), ("GiB", 1 << 30)]
        .iter()
        .find_map(|(suffix, scale)| {
            let number = text
                .strip_suffix(suffix)
                .filter(|number| is_digits(number))?;
            number.parse::<u64>().ok()?.checked_mul(*scale)
        });
    match scaled {
        Some(value) if value <= MOST_BYTES => Ok(value),
        _ => refuse(format!(
            "[[service.unit]] `{unit}` {key}: `{text}` is not a size in KiB, MiB or GiB of at most 1GiB"
        )),
    }
}

fn port_number(text: &str) -> Result<u16, Error> {
    match is_digits(text).then(|| text.parse::<u16>()) {
        Some(Ok(port)) if port != 0 => Ok(port),
        _ => refuse(format!(
            "[[service.port]]: `{text}` is not a port, 1 to 65535"
        )),
    }
}

/// No port of one protocol declared twice, by one unit or two.
fn no_port_twice(ports: &[Port]) -> Result<(), Error> {
    for (index, port) in ports.iter().enumerate() {
        if let Some(other) = ports.iter().take(index).find(|other| {
            other.protocol == port.protocol && other.first <= port.last && port.first <= other.last
        }) {
            return refuse(format!(
                "[[service.port]]: {}-{} of `{}` meets {}-{} of `{}`",
                port.first, port.last, port.unit, other.first, other.last, other.unit
            ));
        }
    }
    Ok(())
}

fn known_unit(table: &Table, key: &str, units: &[&str]) -> Result<String, Error> {
    let name = text(table, key)?;
    if units.contains(&name.as_str()) {
        Ok(name)
    } else {
        refuse(format!(
            "[[{}]] {key}: `{name}` is no unit of the service",
            table.name
        ))
    }
}

fn no_name_twice<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> Result<(), Error> {
    let mut seen: Vec<&str> = Vec::new();
    for name in names {
        if seen.contains(&name) {
            return refuse(format!("{what}: `{name}` twice"));
        }
        seen.push(name);
    }
    Ok(())
}

/// 1 to [`LONGEST_UNIT`] bytes of a-z, 0-9 and -.
fn is_unit_name(name: &str) -> bool {
    (1..=LONGEST_UNIT).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn text(table: &Table, key: &str) -> Result<String, Error> {
    optional(table, key)?.ok_or_else(|| Error(format!("[{}] has no `{key}`", table.name)))
}

fn optional(table: &Table, key: &str) -> Result<Option<String>, Error> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => refuse(format!("[{}] {key}: a string", table.name)),
    }
}
