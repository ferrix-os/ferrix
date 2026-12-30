//! Metrics: a number made of the records an expression matches, for each value
//! of a field (`docs/LOGGING.md` §7.7).
//!
//! ```text
//! metric "NAME" [count | sum FIELD | max FIELD] [where EXPRESSION]
//!               [by FIELD] [show FIELD, ...] [split FIELD] [mark EXPRESSION]
//!
//! metric "Attackers" count where label = "*" by client show owner split label mark message ~ /^login accepted/
//! metric "Web traffic" sum FG_BYTES where FG_STATUS = "*" by client
//! ```
//!
//! * `count` is how many records match, `sum` and `max` are of a field's
//!   number; `count` when none is said.
//! * `by` makes a group for each value a field has, one of all without it. A
//!   record with no such field is in none.
//! * `show` says of each group what other fields are in it, the last value of
//!   each.
//! * `split` says how a group's number is made up, by another field.
//! * `mark` singles out the groups with a record it matches, counted or not.
//!
//! A FIELD is any field of a record, by the names the filter language has for
//! them: what fills them -- a program, a label's rule, [`crate::client`] -- is
//! nothing to a metric.

use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::filter::{self, Expr, Selector};
use crate::label::{quoted_name, starts_or_ends};
use crate::limit::RuleError;
use crate::record::Record;

/// What is made of a group's records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measure {
    /// How many there are.
    Count,
    /// The sum of a field.
    Sum(Selector),
    /// Its highest value.
    Max(Selector),
}

/// A metric.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metric {
    /// Its name.
    pub name: String,
    /// Its definition as written, without the `metric` before it.
    pub text: String,
    /// What is measured.
    pub measure: Measure,
    /// Of which records.
    pub filter: Expr,
    /// A group for each value of this.
    pub by: Option<Selector>,
    /// What else is said of a group.
    pub show: Vec<Selector>,
    /// The number's parts, by this.
    pub split: Option<Selector>,
    /// The groups with such a record are marked.
    pub mark: Option<Expr>,
}

/// The records with one value of a metric's `by`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Group {
    /// The value; empty when the metric has no `by`.
    pub key: String,
    /// What its records have in the fields `show` names, those that have any.
    pub shown: Vec<String>,
    /// The number.
    pub value: u64,
    /// How many records it is made of.
    pub counted: usize,
    /// Its records' place in what was measured, those not counted too.
    pub records: Vec<usize>,
    /// The number's parts, the largest first.
    pub parts: Vec<(String, u64)>,
    /// How many records `mark` matched.
    pub marked: usize,
}

/// Whether `line` (trimmed) is a metric's.
#[must_use]
pub fn is_metric(line: &str) -> bool {
    line.strip_prefix("metric").is_some_and(starts_or_ends)
}

/// The metrics of a rules file; its other lines are others' to read.
///
/// # Errors
///
/// The first metric line that does not read.
pub fn parse(text: &str) -> Result<Vec<Metric>, RuleError> {
    let mut metrics = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if is_metric(line) {
            let one = line.strip_prefix("metric").unwrap_or(line);
            metrics.push(parse_one(one).map_err(|why| RuleError {
                line: index + 1,
                why: String::from(why),
            })?);
        }
    }
    Ok(metrics)
}

/// One definition, without the `metric` before it: `"NAME" count where ...`.
///
/// # Errors
///
/// What is wrong with it.
pub fn parse_one(text: &str) -> Result<Metric, &'static str> {
    let text = text.trim();
    let (name, rest) =
        quoted_name(text).ok_or("a metric begins with its name in quotes: \"NAME\" count ...")?;
    let mut metric = Metric {
        name: String::from(name),
        text: String::from(text),
        measure: Measure::Count,
        filter: Expr::All,
        by: None,
        show: Vec::new(),
        split: None,
        mark: None,
    };
    let mut last = 0;
    for (word, value) in clauses(rest)? {
        let place = ORDER.iter().position(|each| *each == word).unwrap_or(0) + 1;
        // `count`, `sum` and `max` are one place: only one of them is said.
        let place = place.max(3);
        if place <= last {
            return Err(
                "in this order, each once: count, sum or max; where; by; show; split; mark",
            );
        }
        last = place;
        let field = || {
            (!value.is_empty() && !value.contains(char::is_whitespace))
                .then(|| filter::selector(value))
                .ok_or("one field's name is wanted after `sum`, `max`, `by` and `split`")
        };
        let expr = || filter::parse(value).map_err(|error| error.why);
        match word {
            "count" if value.is_empty() => {}
            "count" => return Err("`count` takes no field: it counts records"),
            "sum" => metric.measure = Measure::Sum(field()?),
            "max" => metric.measure = Measure::Max(field()?),
            "where" => metric.filter = expr()?,
            "by" => metric.by = Some(field()?),
            "show" => {
                for name in value.split(',').map(str::trim) {
                    if name.is_empty() || name.contains(char::is_whitespace) {
                        return Err("fields' names are wanted after `show`, with commas between");
                    }
                    metric.show.push(filter::selector(name));
                }
            }
            "split" => metric.split = Some(field()?),
            _ => metric.mark = Some(expr()?),
        }
    }
    Ok(metric)
}

/// The clauses' words, in their order.
const ORDER: [&str; 8] = [
    "count", "sum", "max", "where", "by", "show", "split", "mark",
];

/// `text` parted at its clauses' words, each with what follows it. A word in
/// quotes or in a regular expression is none of them.
fn clauses(text: &str) -> Result<Vec<(&'static str, &str)>, &'static str> {
    let mut found: Vec<(&'static str, usize, usize)> = Vec::new();
    let mut inside: Option<char> = None;
    let mut before = ' ';
    // The last character that was no space: a `/` after `~` begins an expression.
    let mut said = ' ';
    let mut skip = false;
    for (at, c) in text.char_indices() {
        if skip {
            skip = false;
        } else if let Some(end) = inside {
            skip = c == '\\';
            if c == end {
                inside = None;
            }
        } else if matches!(c, '"' | '\'') || c == '/' && said == '~' {
            inside = Some(c);
        } else if before.is_whitespace()
            && let Some(rest) = text.get(at..)
            && let Some(word) = ORDER
                .iter()
                .find(|word| rest.strip_prefix(**word).is_some_and(starts_or_ends))
        {
            found.push((word, at, at + word.len()));
        }
        if !c.is_whitespace() {
            said = c;
        }
        before = c;
    }
    if text.get(..found.first().map_or(text.len(), |first| first.1)) != Some("") {
        return Err("after its name a metric has count, sum, max, where, by, show, split or mark");
    }
    Ok(found
        .iter()
        .enumerate()
        .map(|(index, &(word, _, start))| {
            let end = found.get(index + 1).map_or(text.len(), |next| next.1);
            (word, text.get(start..end).unwrap_or_default().trim())
        })
        .collect())
}

/// `own` and then `builtin`, but for those of `builtin` that `own` names too.
#[must_use]
pub fn together(own: Vec<Metric>, builtin: Vec<Metric>) -> Vec<Metric> {
    let mut all: Vec<Metric> = builtin
        .into_iter()
        .filter(|each| !own.iter().any(|one| one.name == each.name))
        .collect();
    all.extend(own);
    all
}

/// `value` for a quoted value of the filter language that means it and nothing
/// else: `*`, `?` and `[` are a glob's, `\\` a glob's and the quotes' both.
fn as_said(value: &str) -> String {
    let mut said = String::new();
    for c in value.chars() {
        match c {
            '\\' => said.push_str("\\\\\\\\"),
            '*' | '?' | '[' | '"' => said.extend(['\\', c]),
            _ => said.push(c),
        }
    }
    said
}

impl Metric {
    /// The metric over `records`: its groups, those marked first, then those
    /// with the highest number. A group with nothing counted is none.
    #[must_use]
    pub fn groups<'a>(&self, records: impl Iterator<Item = &'a Record>) -> Vec<Group> {
        let mut found: BTreeMap<String, (Group, BTreeMap<String, u64>)> = BTreeMap::new();
        for (at, record) in records.enumerate() {
            let key = match &self.by {
                None => Cow::Borrowed(""),
                Some(by) => match by.read(record) {
                    Some(key) if !key.is_empty() => key,
                    _ => continue,
                },
            };
            if !found.contains_key(&*key) {
                let _ = found.insert(
                    String::from(&*key),
                    (
                        Group {
                            key: String::from(&*key),
                            ..Group::default()
                        },
                        BTreeMap::new(),
                    ),
                );
            }
            let Some((group, parts)) = found.get_mut(&*key) else {
                continue;
            };
            group.records.push(at);
            group.shown.resize(self.show.len(), String::new());
            for (said, field) in group.shown.iter_mut().zip(&self.show) {
                if let Some(value) = field.read(record) {
                    *said = value.into_owned();
                }
            }
            group.marked +=
                usize::from(self.mark.as_ref().is_some_and(|mark| mark.matches(record)));
            if !self.filter.matches(record) {
                continue;
            }
            let number = |field: &Selector| {
                field
                    .read(record)
                    .and_then(|value| value.trim().parse::<u64>().ok())
            };
            let (value, join): (Option<u64>, fn(u64, u64) -> u64) = match &self.measure {
                Measure::Count => (Some(1), u64::saturating_add),
                Measure::Sum(field) => (number(field), u64::saturating_add),
                Measure::Max(field) => (number(field), u64::max),
            };
            let Some(value) = value else {
                continue;
            };
            group.counted += 1;
            group.value = join(group.value, value);
            if let Some(split) = &self.split {
                let part = split.read(record).unwrap_or(Cow::Borrowed("(none)"));
                let part = parts.entry(part.into_owned()).or_default();
                *part = join(*part, value);
            }
        }
        let mut groups: Vec<Group> = found
            .into_values()
            .filter(|(group, _)| group.counted > 0)
            .map(|(mut group, parts)| {
                group.parts = parts.into_iter().collect();
                group.shown.retain(|said| !said.is_empty());
                group.parts.sort_by_key(|part| core::cmp::Reverse(part.1));
                group
            })
            .collect();
        groups.sort_by_key(|group| core::cmp::Reverse((group.marked > 0, group.value)));
        groups
    }

    /// The filter that finds a group's records: every one with its key.
    #[must_use]
    pub fn query(&self, key: &str) -> String {
        match &self.by {
            None => String::from(self.where_text()),
            Some(Selector::Priority) => alloc::format!("priority = {key}"),
            Some(Selector::Fields(names)) => {
                let value = as_said(key);
                let mut text = String::new();
                for name in names {
                    if !text.is_empty() {
                        text.push_str(" or ");
                    }
                    text.push_str(&alloc::format!("{name} = \"{value}\""));
                }
                text
            }
        }
    }

    /// Its `where`'s expression as written.
    fn where_text(&self) -> &str {
        quoted_name(&self.text)
            .and_then(|(_, rest)| clauses(rest).ok())
            .and_then(|all| all.into_iter().find(|(word, _)| *word == "where"))
            .map_or("", |(_, text)| text)
    }
}
