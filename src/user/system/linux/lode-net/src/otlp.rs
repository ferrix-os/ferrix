//! Programs' own logs, from any system: OpenTelemetry's OTLP over HTTP
//! (`POST /v1/logs`, protobuf or JSON) and, for a script, plain JSON
//! (`POST /logs`), made lode's records (`docs/LOGGING.md` §10.5).
//!
//! OTLP's messages are few and its encoding small, so both are read here:
//! protobuf by field number, what is not known skipped, as its rules have it.
//!
//! | OTLP | Record |
//! |---|---|
//! | `body` | `MESSAGE` |
//! | `severity_number` | the level (OpenTelemetry's own mapping to syslog's) |
//! | `time_unix_nano`, else `observed_time_unix_nano` | the time |
//! | resource `service.name`, else the scope's name | `SYSLOG_IDENTIFIER` |
//! | resource `host.name` | the machine |
//! | `trace_id`, `span_id` | `TRACE_ID`, `SPAN_ID` |
//! | any other attribute | its name in capitals, what is no letter or digit `_` |
//!
//! A name that begins with `_` is one lode alone writes, so a sender's loses
//! that beginning.

use ferrix_lode_core::record::{Record, UNSPECIFIED};

use crate::json::Json;

/// The most fields a record is given, and the longest value.
const FIELDS_MAX: usize = 128;
/// The longest value.
const VALUE_MAX: usize = 64 * 1024;
/// How deep one value may be in another.
const DEPTH: usize = 16;

/// A record as a program sent it.
#[derive(Debug, Clone)]
pub struct Sent {
    /// The machine it says it is of.
    pub host: Option<String>,
    /// It, with no sequence number yet.
    pub record: Record,
}

/// What a value of an attribute or a body is.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    /// None given.
    None,
    /// Text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A number, a truth, several or a map: written as JSON.
    Json(Json),
}

impl Value {
    /// Its bytes in a record.
    fn bytes(self) -> Vec<u8> {
        let mut bytes = match self {
            Value::None => Vec::new(),
            Value::Text(text) => text.into_bytes(),
            Value::Bytes(bytes) => bytes,
            Value::Json(json) => json.written().into_bytes(),
        };
        if bytes.len() > VALUE_MAX {
            // Not inside a character.
            let end = (0..=VALUE_MAX)
                .rev()
                .find(|&at| bytes.get(at).is_none_or(|byte| byte & 0xc0 != 0x80))
                .unwrap_or(VALUE_MAX);
            bytes.truncate(end);
        }
        bytes
    }

    /// It as an element of a list or a map.
    fn json(self) -> Json {
        match self {
            Value::None => Json::Null,
            Value::Text(text) => Json::String(text),
            Value::Bytes(bytes) => Json::String(hex(&bytes)),
            Value::Json(json) => json,
        }
    }
}

/// Names and values.
type Attributes = Vec<(String, Value)>;

/// What a log record says, whichever encoding it came in.
#[derive(Debug, Default)]
struct Said {
    /// When, in nanoseconds since 1970; 0 for not said.
    time: u64,
    /// When it was seen.
    seen: u64,
    /// OpenTelemetry's severity.
    severity: u64,
    /// The severity as the program calls it.
    severity_text: String,
    /// The message.
    body: Option<Value>,
    /// Everything else.
    attributes: Attributes,
    /// The trace, as hexadecimal.
    trace: String,
    /// The span.
    span: String,
    /// The event's name.
    event: String,
}

/// The level of OpenTelemetry's severity, as its data model maps syslog's.
fn level_of(severity: u64) -> u8 {
    match severity {
        1..=8 => 7,
        9 => 6,
        10..=12 => 5,
        13..=16 => 4,
        17 => 3,
        18 => 2,
        19 | 20 => 1,
        21..=24 => 0,
        _ => UNSPECIFIED,
    }
}

/// The level a word names: a logging library's, or syslog's.
fn level_named(word: &str) -> Option<u8> {
    Some(match word.to_ascii_lowercase().as_str() {
        "trace" | "debug" | "verbose" | "fine" => 7,
        "info" | "information" | "informational" => 6,
        "notice" => 5,
        "warn" | "warning" => 4,
        "error" | "err" | "severe" => 3,
        "critical" | "crit" => 2,
        "alert" => 1,
        "fatal" | "panic" | "emerg" | "emergency" => 0,
        _ => return None,
    })
}

/// `name` as a field's: capitals, digits and `_`, at most 64 of them, and none
/// of the names a record keeps for its own.
fn field_name(name: &str) -> Option<String> {
    let name: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' => c.to_ascii_uppercase(),
            _ => '_',
        })
        .take(64)
        .collect();
    let name = name.trim_start_matches('_');
    let own = matches!(name, "" | "MESSAGE" | "PRIORITY" | "SYSLOG_IDENTIFIER");
    (!own).then(|| name.to_owned())
}

/// `bytes` in hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Take `name`'s value out of `attributes`, as text.
fn taken(attributes: &mut Attributes, name: &str) -> Option<String> {
    let at = attributes.iter().position(|(key, _)| key == name)?;
    match attributes.remove(at).1 {
        Value::Text(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// The record of `said`, by a program and on a machine its resource names.
fn record_of(said: Said, resource: &Attributes, scope: &str, now_us: u64) -> Sent {
    let mut resource = resource.clone();
    let host = taken(&mut resource, "host.name");
    let service = taken(&mut resource, "service.name")
        .or_else(|| (!scope.is_empty()).then(|| scope.to_owned()));
    let level = match level_of(said.severity) {
        UNSPECIFIED => level_named(&said.severity_text).unwrap_or(UNSPECIFIED),
        level => level,
    };
    let time = [said.time, said.seen]
        .into_iter()
        .find(|&time| time > 0)
        .map_or(now_us, |time| time / 1000);
    let mut record = Record::new(level, time, 0);
    let body = said.body.map(Value::bytes).unwrap_or_default();
    record.push(
        "MESSAGE",
        if body.is_empty() {
            said.event.as_bytes()
        } else {
            &body
        },
    );
    record.push(
        "SYSLOG_IDENTIFIER",
        service.as_deref().unwrap_or("program").as_bytes(),
    );
    record.push("_TRANSPORT", b"otlp");
    for (name, value) in [
        ("TRACE_ID", &said.trace),
        ("SPAN_ID", &said.span),
        ("EVENT_NAME", &said.event),
    ] {
        if !value.is_empty() {
            record.push(name, value.as_bytes());
        }
    }
    if !scope.is_empty() && service.as_deref() != Some(scope) {
        record.push("OTEL_SCOPE", scope.as_bytes());
    }
    for (name, value) in said.attributes.into_iter().chain(resource) {
        if record.fields.len() >= FIELDS_MAX {
            break;
        }
        // What the software that sent it is, is on every record alike.
        if name.starts_with("telemetry.sdk.") {
            continue;
        }
        if let Some(name) = field_name(&name) {
            record.push_untrusted(&name, &value.bytes());
        }
    }
    Sent { host, record }
}

// --- protobuf ------------------------------------------------------------

/// A field of a protobuf message.
enum Wire<'a> {
    /// A varint, or a fixed number.
    Number(u64),
    /// A message, a string or bytes.
    Bytes(&'a [u8]),
}

/// A message's fields, by number; an error for one that does not read.
struct Message<'a> {
    /// What is left of it.
    rest: &'a [u8],
}

impl<'a> Message<'a> {
    /// A varint.
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0_u64;
        for at in 0..10 {
            let (&byte, rest) = self.rest.split_first()?;
            self.rest = rest;
            value |= u64::from(byte & 0x7f).checked_shl(7 * at).unwrap_or(0);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    /// The next `count` bytes.
    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.rest.split_at_checked(count)?;
        self.rest = rest;
        Some(bytes)
    }

    /// The next field; `Some(None)` at the end.
    fn next(&mut self) -> Option<Option<(u64, Wire<'a>)>> {
        if self.rest.is_empty() {
            return Some(None);
        }
        let key = self.varint()?;
        let little = |bytes: &[u8]| {
            bytes
                .iter()
                .rev()
                .fold(0_u64, |value, &byte| value << 8 | u64::from(byte))
        };
        let value = match key & 7 {
            0 => Wire::Number(self.varint()?),
            1 => Wire::Number(little(self.bytes(8)?)),
            2 => {
                let length = usize::try_from(self.varint()?).ok()?;
                Wire::Bytes(self.bytes(length)?)
            }
            5 => Wire::Number(little(self.bytes(4)?)),
            _ => return None,
        };
        Some(Some((key >> 3, value)))
    }
}

/// Each field of `message` given to `take`.
fn fields<'a>(message: &'a [u8], mut take: impl FnMut(u64, Wire<'a>) -> Option<()>) -> Option<()> {
    let mut message = Message { rest: message };
    while let Some((number, value)) = message.next()? {
        take(number, value)?;
    }
    Some(())
}

/// Bytes as text, what is no UTF-8 replaced.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// An `AnyValue`.
fn any_value(message: &[u8], depth: usize) -> Option<Value> {
    if depth > DEPTH {
        return None;
    }
    let mut value = Value::None;
    fields(message, |number, wire| {
        value = match (number, wire) {
            (1, Wire::Bytes(bytes)) => Value::Text(text(bytes)),
            (2, Wire::Number(number)) => Value::Json(Json::Bool(number != 0)),
            (3, Wire::Number(number)) => {
                Value::Json(Json::Number(number.cast_signed().to_string()))
            }
            (4, Wire::Number(number)) => match f64::from_bits(number) {
                number if number.is_finite() => Value::Json(Json::Number(number.to_string())),
                number => Value::Text(number.to_string()),
            },
            (5, Wire::Bytes(list)) => {
                let mut items = Vec::new();
                fields(list, |number, wire| {
                    if let (1, Wire::Bytes(item)) = (number, wire) {
                        items.push(any_value(item, depth + 1)?.json());
                    }
                    Some(())
                })?;
                Value::Json(Json::Array(items))
            }
            (6, Wire::Bytes(list)) => {
                let mut members = Attributes::new();
                fields(list, |number, wire| {
                    if let (1, Wire::Bytes(member)) = (number, wire) {
                        members.push(key_value(member, depth + 1)?);
                    }
                    Some(())
                })?;
                Value::Json(Json::Object(
                    members
                        .into_iter()
                        .map(|(name, value)| (name, value.json()))
                        .collect(),
                ))
            }
            (7, Wire::Bytes(bytes)) => Value::Bytes(bytes.to_vec()),
            _ => return Some(()),
        };
        Some(())
    })?;
    Some(value)
}

/// A `KeyValue`.
fn key_value(message: &[u8], depth: usize) -> Option<(String, Value)> {
    let (mut name, mut value) = (String::new(), Value::None);
    fields(message, |number, wire| {
        match (number, wire) {
            (1, Wire::Bytes(bytes)) => name = text(bytes),
            (2, Wire::Bytes(bytes)) => value = any_value(bytes, depth)?,
            _ => {}
        }
        Some(())
    })?;
    Some((name, value))
}

/// A `LogRecord`.
fn log_record(message: &[u8]) -> Option<Said> {
    let mut said = Said::default();
    fields(message, |number, wire| {
        match (number, wire) {
            (1, Wire::Number(time)) => said.time = time,
            (2, Wire::Number(severity)) => said.severity = severity,
            (3, Wire::Bytes(bytes)) => said.severity_text = text(bytes),
            (5, Wire::Bytes(bytes)) => said.body = Some(any_value(bytes, 0)?),
            (6, Wire::Bytes(bytes)) => said.attributes.push(key_value(bytes, 0)?),
            (9, Wire::Bytes(bytes)) => said.trace = hex(bytes),
            (10, Wire::Bytes(bytes)) => said.span = hex(bytes),
            (11, Wire::Number(time)) => said.seen = time,
            (12, Wire::Bytes(bytes)) => said.event = text(bytes),
            _ => {}
        }
        Some(())
    })?;
    Some(said)
}

/// The name of an `InstrumentationScope`.
fn scope_name(message: &[u8]) -> Option<String> {
    let mut name = String::new();
    fields(message, |number, wire| {
        if let (1, Wire::Bytes(bytes)) = (number, wire) {
            name = text(bytes);
        }
        Some(())
    })?;
    Some(name)
}

/// The records of an `ExportLogsServiceRequest` in protobuf, taken at
/// `now_us`.
///
/// # Errors
///
/// A message that does not read.
pub fn protobuf(body: &[u8], now_us: u64) -> Result<Vec<Sent>, String> {
    let mut out = Vec::new();
    let read = fields(body, |number, wire| {
        let (1, Wire::Bytes(resource_logs)) = (number, wire) else {
            return Some(());
        };
        let mut resource = Attributes::new();
        let mut scopes: Vec<&[u8]> = Vec::new();
        fields(resource_logs, |number, wire| {
            match (number, wire) {
                (1, Wire::Bytes(bytes)) => fields(bytes, |number, wire| {
                    if let (1, Wire::Bytes(bytes)) = (number, wire) {
                        resource.push(key_value(bytes, 0)?);
                    }
                    Some(())
                })?,
                (2, Wire::Bytes(bytes)) => scopes.push(bytes),
                _ => {}
            }
            Some(())
        })?;
        for scope_logs in scopes {
            let mut scope = String::new();
            let mut records: Vec<&[u8]> = Vec::new();
            fields(scope_logs, |number, wire| {
                match (number, wire) {
                    (1, Wire::Bytes(bytes)) => scope = scope_name(bytes)?,
                    (2, Wire::Bytes(bytes)) => records.push(bytes),
                    _ => {}
                }
                Some(())
            })?;
            for record in records {
                out.push(record_of(log_record(record)?, &resource, &scope, now_us));
            }
        }
        Some(())
    });
    read.map(|()| out)
        .ok_or_else(|| String::from("not an ExportLogsServiceRequest"))
}

// --- OTLP's JSON ---------------------------------------------------------

/// An `AnyValue` in JSON.
fn json_value(value: &Json) -> Value {
    if let Some(value) = value.get("stringValue") {
        Value::Text(value.text().unwrap_or_default().to_owned())
    } else if let Some(value) = value.get("boolValue") {
        Value::Json(value.clone())
    } else if let Some(value) = value.get("intValue").or_else(|| value.get("doubleValue")) {
        // A 64-bit one comes as a string.
        let text = value.text().unwrap_or_default().to_owned();
        if text.parse::<f64>().is_ok_and(f64::is_finite) {
            Value::Json(Json::Number(text))
        } else {
            Value::Text(text)
        }
    } else if let Some(list) = value.get("arrayValue") {
        let items = list.get("values").map(Json::items).unwrap_or_default();
        Value::Json(Json::Array(
            items.iter().map(|item| json_value(item).json()).collect(),
        ))
    } else if let Some(list) = value.get("kvlistValue") {
        Value::Json(Json::Object(
            json_attributes(list.get("values"))
                .into_iter()
                .map(|(name, value)| (name, value.json()))
                .collect(),
        ))
    } else if let Some(value) = value.get("bytesValue") {
        // Base64, left as it is: text already.
        Value::Text(value.text().unwrap_or_default().to_owned())
    } else {
        Value::None
    }
}

/// A list of `KeyValue` in JSON.
fn json_attributes(list: Option<&Json>) -> Attributes {
    list.map(Json::items)
        .unwrap_or_default()
        .iter()
        .filter_map(|each| {
            let name = each.get("key")?.text()?.to_owned();
            Some((name, each.get("value").map_or(Value::None, json_value)))
        })
        .collect()
}

/// The records of an `ExportLogsServiceRequest` in JSON, taken at `now_us`.
///
/// # Errors
///
/// A body that is no JSON object with `resourceLogs`.
pub fn json(body: &str, now_us: u64) -> Result<Vec<Sent>, String> {
    let request = Json::read(body).ok_or("not JSON")?;
    let logs = request.get("resourceLogs").ok_or("no resourceLogs")?;
    let mut out = Vec::new();
    for resource_logs in logs.items() {
        let resource = json_attributes(
            resource_logs
                .get("resource")
                .and_then(|resource| resource.get("attributes")),
        );
        let scopes = resource_logs.get("scopeLogs").map(Json::items);
        for scope_logs in scopes.unwrap_or_default() {
            let scope = scope_logs
                .get("scope")
                .and_then(|scope| scope.get("name"))
                .and_then(Json::text)
                .unwrap_or_default();
            let records = scope_logs.get("logRecords").map(Json::items);
            for record in records.unwrap_or_default() {
                let words = |name: &str| {
                    record
                        .get(name)
                        .and_then(Json::text)
                        .unwrap_or_default()
                        .to_owned()
                };
                let number = |name: &str| words(name).parse::<u64>().unwrap_or(0);
                let said = Said {
                    time: number("timeUnixNano"),
                    seen: number("observedTimeUnixNano"),
                    severity: number("severityNumber"),
                    severity_text: words("severityText"),
                    body: record.get("body").map(json_value),
                    attributes: json_attributes(record.get("attributes")),
                    trace: words("traceId"),
                    span: words("spanId"),
                    event: words("eventName"),
                };
                out.push(record_of(said, &resource, scope, now_us));
            }
        }
    }
    Ok(out)
}

// --- a script's own ------------------------------------------------------

/// A time as programs write one: seconds, milliseconds, microseconds or
/// nanoseconds since 1970, told apart by their size, or RFC 3339.
fn time_us(value: &Json) -> Option<u64> {
    let text = value.text()?;
    if let Ok(number) = text.parse::<f64>() {
        let us = match number {
            n if n < 1e11 => n * 1e6,
            n if n < 1e14 => n * 1e3,
            n if n < 1e17 => n,
            n => n / 1e3,
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a time past 1970, and what is not is refused"
        )]
        return (1.0..1.8e19).contains(&us).then_some(us as u64);
    }
    let digits = |from: usize, to: usize| text.get(from..to)?.parse::<u32>().ok();
    let marks = [(4, '-'), (7, '-'), (13, ':'), (16, ':')];
    if !marks
        .iter()
        .all(|&(at, mark)| text.get(at..=at).is_some_and(|c| c.starts_with(mark)))
    {
        return None;
    }
    let (month, day) = (digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut rest = text.get(19..)?;
    let mut micros = 0;
    if let Some(after) = rest.strip_prefix('.') {
        let end = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        let (fraction, zone) = after.split_at_checked(end)?;
        micros = format!("{fraction:0<6}").get(..6)?.parse::<i64>().ok()?;
        rest = zone;
    }
    let offset = match rest {
        "" | "Z" | "z" => 0,
        zone => {
            let sign = match zone.get(..1)? {
                "+" => 1,
                "-" => -1,
                _ => return None,
            };
            let (hours, minutes) = (zone.get(1..3)?, zone.get(zone.len().checked_sub(2)?..)?);
            sign * (hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60)
        }
    };
    let days = ferrix_lode_core::time::days(i64::from(digits(0, 4)?), month, day);
    let seconds = days * 86_400 + i64::from(hour * 3600 + minute * 60 + second.min(59)) - offset;
    u64::try_from(seconds * 1_000_000 + micros).ok()
}

/// The records of a script's JSON, taken at `now_us`: one object, an array of
/// them, or one a line. `message` (or `msg`), `level` (or `severity`),
/// `service` (or `logger`, `app`), `time` (or `timestamp`, `ts`) and `host`
/// are what they say; every other member is a field.
///
/// # Errors
///
/// What is no object, with its line.
pub fn plain(body: &str, now_us: u64) -> Result<Vec<Sent>, String> {
    let objects = match Json::read(body) {
        Some(Json::Array(items)) => items,
        Some(one) => vec![one],
        None => body
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, line)| Json::read(line).ok_or_else(|| format!("line {}: not JSON", at + 1)))
            .collect::<Result<_, _>>()?,
    };
    objects
        .into_iter()
        .enumerate()
        .map(|(at, object)| {
            let Json::Object(mut members) = object else {
                return Err(format!("record {}: not an object", at + 1));
            };
            let mut take = |names: &[&str]| {
                let at = members
                    .iter()
                    .position(|(name, _)| names.contains(&name.to_ascii_lowercase().as_str()))?;
                Some(members.remove(at).1)
            };
            let message = take(&["message", "msg"]);
            let level = take(&["level", "severity"]);
            let service = take(&["service", "logger", "app"]);
            let time = take(&["time", "timestamp", "ts"]);
            let host = take(&["host", "hostname"]);
            let level = level.as_ref().and_then(Json::text).and_then(|text| {
                level_named(text).or_else(|| text.parse().ok().filter(|&level| level < 8))
            });
            let mut record = Record::new(
                level.unwrap_or(UNSPECIFIED),
                time.as_ref().and_then(time_us).unwrap_or(now_us),
                0,
            );
            let bytes = |value: Json| match value {
                Json::String(text) | Json::Number(text) => Value::Text(text).bytes(),
                Json::Null => Vec::new(),
                other => Value::Json(other).bytes(),
            };
            record.push("MESSAGE", &message.map(bytes).unwrap_or_default());
            let service = service.map(bytes).filter(|service| !service.is_empty());
            record.push(
                "SYSLOG_IDENTIFIER",
                service.as_deref().unwrap_or(b"program"),
            );
            record.push("_TRANSPORT", b"json");
            for (name, value) in members.into_iter().take(FIELDS_MAX) {
                if let Some(name) = field_name(&name) {
                    record.push_untrusted(&name, &bytes(value));
                }
            }
            let host = host
                .as_ref()
                .and_then(Json::text)
                .filter(|host| !host.is_empty())
                .map(str::to_owned);
            Ok(Sent { host, record })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Sent, json, plain, protobuf};

    /// A field: its number and its bytes.
    fn part(number: u8, bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![number << 3 | 2];
        let mut length = bytes.len();
        while length > 0x7f {
            out.push(u8::try_from(length & 0x7f).unwrap() | 0x80);
            length >>= 7;
        }
        out.push(u8::try_from(length).unwrap());
        out.extend_from_slice(bytes);
        out
    }

    fn pair(name: &str, value: &[u8]) -> Vec<u8> {
        [part(1, name.as_bytes()), part(2, value)].concat()
    }

    fn said(sent: &Sent, name: &str) -> Option<String> {
        sent.record.get_str(name).map(str::to_owned)
    }

    #[test]
    fn otlp_in_protobuf_and_in_json_say_the_same() {
        let nanos = 1_798_625_723_127_835_000_u64;
        let list = [part(1, &part(1, b"a")), part(1, &[0x18, 7])].concat();
        let record = [
            [vec![0x09], nanos.to_le_bytes().to_vec()].concat(),
            vec![0x10, 13],
            part(3, b"WARN"),
            part(5, &part(1, "disk \u{e9}".as_bytes())),
            part(6, &pair("http.status-code", &[0x18, 0xac, 0x02])),
            part(6, &pair("list", &part(5, &list))),
            part(6, &pair("_forged", &part(1, b"x"))),
            part(6, &pair("message", &part(1, b"not this"))),
            part(9, &[0xab; 16]),
            // A field of a later version, skipped.
            vec![0xf8, 0x01, 0x05],
        ]
        .concat();
        let resource = [
            part(1, &pair("service.name", &part(1, b"backup"))),
            part(1, &pair("host.name", &part(1, b"box"))),
            part(1, &pair("telemetry.sdk.name", &part(1, b"x"))),
        ]
        .concat();
        let scope = [part(1, &part(1, b"backup.disk")), part(2, &record)].concat();
        let body = part(1, &[part(1, &resource), part(2, &scope)].concat());
        let from_protobuf = protobuf(&body, 5).unwrap();
        let text = r#"{"resourceLogs":[{"resource":{"attributes":[
            {"key":"service.name","value":{"stringValue":"backup"}},
            {"key":"host.name","value":{"stringValue":"box"}}]},
            "scopeLogs":[{"scope":{"name":"backup.disk"},"logRecords":[{
            "timeUnixNano":"1798625723127835000","severityNumber":13,"severityText":"WARN",
            "body":{"stringValue":"disk \u00e9"},"traceId":"abababababababababababababababab",
            "attributes":[{"key":"http.status-code","value":{"intValue":"300"}},
            {"key":"list","value":{"arrayValue":{"values":[{"stringValue":"a"},{"intValue":7}]}}},
            {"key":"_forged","value":{"stringValue":"x"}}]}]}]}]}"#;
        let from_json = json(text, 5).unwrap();
        for sent in [&from_protobuf[0], &from_json[0]] {
            assert_eq!(sent.host.as_deref(), Some("box"));
            assert_eq!(sent.record.realtime_us, nanos / 1000);
            assert_eq!(sent.record.priority, 4);
            assert_eq!(said(sent, "MESSAGE").as_deref(), Some("disk \u{e9}"));
            assert_eq!(said(sent, "SYSLOG_IDENTIFIER").as_deref(), Some("backup"));
            assert_eq!(said(sent, "OTEL_SCOPE").as_deref(), Some("backup.disk"));
            assert_eq!(said(sent, "HTTP_STATUS_CODE").as_deref(), Some("300"));
            assert_eq!(said(sent, "LIST").as_deref(), Some(r#"["a",7]"#));
            assert_eq!(said(sent, "TRACE_ID").unwrap(), "ab".repeat(16));
            // Only lode writes a name with `_` before it.
            assert_eq!(said(sent, "_FORGED"), None);
            assert_eq!(said(sent, "FORGED").as_deref(), Some("x"));
            assert_eq!(said(sent, "TELEMETRY_SDK_NAME"), None);
        }
        assert_eq!((from_protobuf.len(), from_json.len()), (1, 1));
        // Cut anywhere, it is refused or shorter, and never a panic.
        for end in 0..body.len() {
            let _ = protobuf(&body[..end], 5);
        }
        assert!(protobuf(b"\xff\xff\xff", 5).is_err());
        assert!(json("{}", 5).is_err() && json("[", 5).is_err());
        assert!(protobuf(b"", 5).unwrap().is_empty());
        // A value in a value in a value is bounded.
        let mut deep = part(1, b"x");
        for _ in 0..100 {
            deep = part(5, &part(1, &deep));
        }
        let record = part(5, &deep);
        let body = part(1, &part(2, &part(2, &record)));
        assert!(protobuf(&body, 5).is_err());
    }

    #[test]
    fn a_script_says_what_it_likes() {
        let one = |text: &str| plain(text, 9).unwrap().remove(0);
        let sent = one(
            r#"{"msg":"done","level":"WARN","service":"backup","time":"2026-12-30T12:15:23.5+02:00",
                "host":"box","size":12,"ok":true,"more":{"a":[1]}}"#,
        );
        assert_eq!(sent.record.priority, 4);
        assert_eq!(sent.record.realtime_us, 1_798_625_723_500_000);
        assert_eq!(sent.host.as_deref(), Some("box"));
        assert_eq!(said(&sent, "MESSAGE").as_deref(), Some("done"));
        assert_eq!(said(&sent, "SIZE").as_deref(), Some("12"));
        assert_eq!(said(&sent, "OK").as_deref(), Some("true"));
        assert_eq!(said(&sent, "MORE").as_deref(), Some(r#"{"a":[1]}"#));
        for (time, us) in [
            ("1798625723", 1_798_625_723_000_000),
            ("1798625723127", 1_798_625_723_127_000),
            ("1798625723127835", 1_798_625_723_127_835),
            ("\"2026-12-30T10:15:23Z\"", 1_798_625_723_000_000),
            ("\"yesterday\"", 9),
            ("-5", 9),
        ] {
            let sent = one(&format!(r#"{{"message":"x","ts":{time}}}"#));
            assert_eq!(sent.record.realtime_us, us, "{time}");
        }
        assert_eq!(plain("{\"a\":1}\n\n{\"a\":2}\n", 9).unwrap().len(), 2);
        assert_eq!(plain("[{\"a\":1},{\"a\":2},{}]", 9).unwrap().len(), 3);
        assert_eq!(
            plain("{\"a\":1}\nnope\n", 9).unwrap_err(),
            "line 2: not JSON"
        );
        assert!(plain("[1]", 9).is_err());
    }
}
