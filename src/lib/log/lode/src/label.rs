//! Labels: what a record is about, said by a rule rather than by whoever
//! wrote it (`docs/LOGGING.md` §7.6).
//!
//! ```text
//! label "my scanner" where FG_FIELDS ~ "my-scanner/"
//! nolabel where client = "192.0.2.0/24"
//! ```
//!
//! A rule is an expression of the filter language ([`crate::filter`]). The
//! first that matches decides: `label` names the record, `nolabel` says it
//! gets no name. A label is put on a record as it is read, in the field
//! [`LABEL`], so a rule written today names last month's records too, and the
//! store holds what was said and nothing else.
//!
//! lode's own rules ([`BUILTIN`]) are a file in the same language.

use alloc::string::String;
use alloc::vec::Vec;

use crate::filter::{self, Expr};
use crate::limit::RuleError;
use crate::record::Record;

/// The field a label is read from.
pub const LABEL: &str = "LABEL";

/// lode's own labels and metrics, as a rules file.
pub const BUILTIN: &str = include_str!("../rules/builtin.rules");

/// A rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// The name it gives; none for a `nolabel`.
    pub name: Option<String>,
    /// Which records it decides.
    pub filter: Expr,
}

/// Whether `line` (trimmed) is a label's or a `nolabel`.
#[must_use]
pub fn is_label(line: &str) -> bool {
    ["label", "nolabel"]
        .iter()
        .any(|word| line.strip_prefix(word).is_some_and(starts_or_ends))
}

/// Whether `rest` is nothing, or parted from the word before it.
pub(crate) fn starts_or_ends(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

/// The labels of a rules file; its other lines are others' to read.
///
/// # Errors
///
/// The first label line that does not read.
pub fn parse(text: &str) -> Result<Vec<Label>, RuleError> {
    let mut labels = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if is_label(line) {
            labels.push(parse_one(line).map_err(|why| RuleError {
                line: index + 1,
                why: String::from(why),
            })?);
        }
    }
    Ok(labels)
}

/// A quoted name at `text`'s start, and what follows it.
pub(crate) fn quoted_name(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = text.trim_start().strip_prefix('"')?.split_once('"')?;
    let fits = !name.is_empty() && name.len() <= 64 && !name.chars().any(char::is_control);
    fits.then_some((name, rest.trim_start()))
}

/// One line.
fn parse_one(line: &str) -> Result<Label, &'static str> {
    let (name, rest) = match line.strip_prefix("nolabel") {
        Some(rest) => (None, rest.trim_start()),
        None => {
            let (name, rest) = line
                .strip_prefix("label")
                .and_then(quoted_name)
                .ok_or("label \"NAME\" where EXPRESSION, the name 1 to 64 printable bytes")?;
            (Some(String::from(name)), rest)
        }
    };
    let expr = rest
        .strip_prefix("where")
        .filter(|rest| starts_or_ends(rest))
        .ok_or("a rule is `where EXPRESSION`")?;
    Ok(Label {
        name,
        filter: filter::parse(expr.trim()).map_err(|parse| parse.why)?,
    })
}

/// `own` and then `builtin`, but for those of `builtin` that `own` names too.
#[must_use]
pub fn together(own: Vec<Label>, builtin: Vec<Label>) -> Vec<Label> {
    let mut all = own;
    let named = all.len();
    for each in builtin {
        let replaced = all
            .iter()
            .take(named)
            .any(|one| one.name.is_some() && one.name == each.name);
        if !replaced {
            all.push(each);
        }
    }
    all
}

/// The label `rules` give `record`, if any; one it has already is its own.
#[must_use]
pub fn of<'r>(rules: &'r [Label], record: &Record) -> Option<&'r str> {
    if record.get(LABEL).is_some() {
        return None;
    }
    rules
        .iter()
        .find(|rule| rule.filter.matches(record))
        .and_then(|rule| rule.name.as_deref())
}
