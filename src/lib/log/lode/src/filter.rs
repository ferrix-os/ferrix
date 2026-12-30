//! The filter language's core (`docs/LOGGING.md` §6): one expression used
//! by the command line now, and by ingest rules, retention and forwarding as
//! they come.
//!
//! ```text
//! expr  := or
//! or    := and ("or" and)*
//! and   := unary ("and" unary)*
//! unary := ("not" | "!") unary | "(" expr ")" | test
//! test  := field op value
//! op    := "=" | "!=" | "<" | "<=" | ">" | ">=" | "~" | "!~"
//! value := "quoted, with \" and \\" | a bare word
//!        | /a regular expression/ | /one in any case/i      (after `~` and `!~`)
//! ```
//!
//! `=` and `!=` match a glob (`*`, `?`, `[...]`, `[!...]`) against the whole
//! value; `~` and `!~` look for it anywhere in the value, or for a regular
//! expression ([`crate::regex`]) written between slashes, a `/` in it as
//! `\/`: `message ~ /took [0-9]{3,} ms/`. A value that begins with a slash
//! and is none is quoted: `message ~ "/dev/null"`. `priority` (or `level`)
//! compares levels by number or name (`priority <= err`); `unspecified`, a
//! record with no level, is outside every range and matches only `=` and
//! `!=` (`level = unspecified`). The short names `unit`, `id`,
//! `message`, `pid`, `transport`, `subsystem`, `mark`, `crash`, `rule`, `label`, `client`, `country`,
//! `owner` and `session` stand for the
//! fields they mean; any other name is a field's own, upper case. A test on
//! a field the record does not have is false for `=`, `<`, `>` and `~`, and
//! true for `!=` and `!~`.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use crate::record::{Record, UNSPECIFIED, level};
use crate::regex::Regex;

/// A parsed expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// Both.
    And(Box<Expr>, Box<Expr>),
    /// Either.
    Or(Box<Expr>, Box<Expr>),
    /// Not.
    Not(Box<Expr>),
    /// A test.
    Test(Test),
    /// Every record.
    All,
}

/// One comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// What is compared.
    pub field: Selector,
    /// How.
    pub op: Op,
    /// With what; a regular expression's text when `pattern` has it.
    pub value: Vec<u8>,
    /// The regular expression `~` and `!~` look for, when it is one.
    pub pattern: Option<Box<Pattern>>,
}

/// A compiled regular expression, the same as another made from the same
/// text.
#[derive(Debug, Clone)]
pub struct Pattern {
    /// Its text, and whether case is ignored.
    text: (String, bool),
    /// It compiled.
    regex: Regex,
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Pattern {}

/// What a test reads off a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// The level.
    Priority,
    /// The first of these fields the record has.
    Fields(Vec<String>),
}

/// The levels' names, by number, as this language has them.
const LEVELS: [&str; 8] = [
    "emerg", "alert", "crit", "err", "warning", "notice", "info", "debug",
];

impl Selector {
    /// What it is in `record`, as text.
    #[must_use]
    pub fn read<'a>(&self, record: &'a Record) -> Option<Cow<'a, str>> {
        match self {
            Selector::Priority => Some(Cow::Borrowed(
                LEVELS
                    .get(usize::from(record.priority))
                    .copied()
                    .unwrap_or("unspecified"),
            )),
            Selector::Fields(names) => names
                .iter()
                .find_map(|name| record.get(name))
                .map(String::from_utf8_lossy),
        }
    }
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Matches the glob.
    Eq,
    /// Does not.
    Ne,
    /// Less.
    Lt,
    /// Less or equal.
    Le,
    /// Greater.
    Gt,
    /// Greater or equal.
    Ge,
    /// Contains the glob.
    Has,
    /// Does not contain it.
    HasNot,
}

impl Expr {
    /// `self` and `other`, where either may be [`Expr::All`].
    #[must_use]
    pub fn and(self, other: Expr) -> Expr {
        match (self, other) {
            (Expr::All, other) | (other, Expr::All) => other,
            (left, right) => Expr::And(Box::new(left), Box::new(right)),
        }
    }

    /// `self` or `other`.
    #[must_use]
    pub fn or(self, other: Expr) -> Expr {
        Expr::Or(Box::new(self), Box::new(other))
    }

    /// Whether `record` matches.
    #[must_use]
    pub fn matches(&self, record: &Record) -> bool {
        match self {
            Expr::All => true,
            Expr::And(left, right) => left.matches(record) && right.matches(record),
            Expr::Or(left, right) => left.matches(record) || right.matches(record),
            Expr::Not(inner) => !inner.matches(record),
            Expr::Test(test) => test.matches(record),
        }
    }
}

impl Test {
    /// A test that field `name` (or a short name) equals the glob `value`.
    #[must_use]
    pub fn field(name: &str, op: Op, value: &[u8]) -> Test {
        Test {
            field: selector(name),
            op,
            value: Vec::from(value),
            pattern: None,
        }
    }

    /// Whether `~`'s value is somewhere in `text`.
    fn found(&self, text: &[u8]) -> bool {
        match &self.pattern {
            Some(pattern) => pattern.regex.is_match(text),
            None => contains(&self.value, text),
        }
    }

    /// Whether `record` passes.
    #[must_use]
    pub fn matches(&self, record: &Record) -> bool {
        match &self.field {
            Selector::Priority => {
                let Some(wanted) = core::str::from_utf8(&self.value).ok().and_then(level) else {
                    return false;
                };
                // Unspecified is a level of its own, outside every range:
                // only `=` and `!=` compare with it.
                if record.priority == UNSPECIFIED || wanted == UNSPECIFIED {
                    return match self.op {
                        Op::Eq | Op::Has => record.priority == wanted,
                        Op::Ne | Op::HasNot => record.priority != wanted,
                        _ => false,
                    };
                }
                compare(self.op, record.priority.cmp(&wanted), || {
                    record.priority == wanted
                })
            }
            Selector::Fields(names) => {
                let value = names.iter().find_map(|name| record.get(name));
                let Some(value) = value else {
                    return matches!(self.op, Op::Ne | Op::HasNot);
                };
                match self.op {
                    Op::Eq => glob(&self.value, value),
                    Op::Ne => !glob(&self.value, value),
                    Op::Has => self.found(value),
                    Op::HasNot => !self.found(value),
                    op => compare(op, order(value, &self.value), || false),
                }
            }
        }
    }
}

/// `op` applied to an ordering; `equal` decides `=` and `!=` where the
/// ordering is not what they mean.
fn compare(op: Op, ordering: core::cmp::Ordering, equal: impl Fn() -> bool) -> bool {
    use core::cmp::Ordering::{Equal, Greater, Less};
    match op {
        Op::Eq | Op::Has => equal() || ordering == Equal,
        Op::Ne | Op::HasNot => !(equal() || ordering == Equal),
        Op::Lt => ordering == Less,
        Op::Le => ordering != Greater,
        Op::Gt => ordering == Greater,
        Op::Ge => ordering != Less,
    }
}

/// Two values in order: as numbers when both are, else as bytes.
fn order(left: &[u8], right: &[u8]) -> core::cmp::Ordering {
    let number = |bytes: &[u8]| {
        core::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.trim().parse::<i128>().ok())
    };
    match (number(left), number(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => left.cmp(right),
    }
}

/// What a name in an expression reads.
#[must_use]
pub fn selector(name: &str) -> Selector {
    let names: &[&str] = match name {
        "priority" | "PRIORITY" | "prio" | "level" | "FERRIX_LEVEL" => {
            return Selector::Priority;
        }
        "unit" => &["_SYSTEMD_UNIT", "UNIT"],
        "id" | "identifier" => &["SYSLOG_IDENTIFIER"],
        "message" | "msg" => &["MESSAGE"],
        "pid" => &["_PID", "SYSLOG_PID"],
        "transport" => &["_TRANSPORT"],
        "subsystem" => &["FERRIX_SUBSYSTEM"],
        "mark" => &["MARK"],
        "crash" => &["CRASH_SIGNAL"],
        "rule" => &["RULE"],
        "label" => &[crate::label::LABEL],
        "client" => &[crate::client::CLIENT],
        "sender" => &["_LODE_SENDER"],
        "country" => &[crate::nets::COUNTRY],
        "owner" => &[crate::nets::OWNER],
        "session" => &["SESSION_ID"],
        "driver" => &["_FERRIX_DRIVER"],
        "invocation" => &["_SYSTEMD_INVOCATION_ID"],
        "event" => &["FERRIX_EVENT"],
        "stream" => &["_STREAM"],
        "uid" => &["_UID"],
        other => {
            return Selector::Fields(alloc::vec![String::from(other)]);
        }
    };
    Selector::Fields(names.iter().map(|name| String::from(*name)).collect())
}

/// Whether the glob `pattern` matches all of `text`: `*`, `?`, `[...]` and
/// `[!...]`, with `\` taking the next byte as it is.
#[must_use]
pub fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        let step = match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, t));
                p += 1;
                continue;
            }
            Some(_) => one(pattern, p, text.get(t).copied().unwrap_or(0)),
            None => None,
        };
        if let Some(next) = step {
            p = next;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern
        .get(p..)
        .unwrap_or_default()
        .iter()
        .all(|&byte| byte == b'*')
}

/// Whether the glob element at `p` takes `byte`: where the pattern goes on.
fn one(pattern: &[u8], p: usize, byte: u8) -> Option<usize> {
    match pattern.get(p)? {
        b'?' => Some(p + 1),
        b'\\' => (pattern.get(p + 1) == Some(&byte)).then_some(p + 2),
        b'[' => {
            let mut at = p + 1;
            let negated = matches!(pattern.get(at), Some(b'!' | b'^'));
            if negated {
                at += 1;
            }
            let mut hit = false;
            let mut first = true;
            loop {
                let &current = pattern.get(at)?;
                if current == b']' && !first {
                    break;
                }
                first = false;
                if pattern.get(at + 1) == Some(&b'-')
                    && let Some(&high) = pattern.get(at + 2)
                    && high != b']'
                {
                    hit |= (current..=high).contains(&byte);
                    at += 3;
                } else {
                    hit |= current == byte;
                    at += 1;
                }
            }
            (hit != negated).then_some(at + 1)
        }
        &literal => (literal == byte).then_some(p + 1),
    }
}

/// Whether the glob `pattern` matches some part of `text`.
#[must_use]
pub fn contains(pattern: &[u8], text: &[u8]) -> bool {
    let mut wrapped = Vec::with_capacity(pattern.len() + 2);
    wrapped.push(b'*');
    wrapped.extend_from_slice(pattern);
    wrapped.push(b'*');
    glob(&wrapped, text)
}

/// Why an expression did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Where, in bytes.
    pub at: usize,
    /// What was wrong.
    pub why: &'static str,
}

/// Parse `text`.
///
/// # Errors
///
/// [`ParseError`] for text that is not an expression.
pub fn parse(text: &str) -> Result<Expr, ParseError> {
    let tokens = tokens(text)?;
    let mut parser = Parser { tokens, at: 0 };
    let expr = parser.or()?;
    match parser.tokens.get(parser.at) {
        None => Ok(expr),
        Some((at, _)) => Err(ParseError {
            at: *at,
            why: "more after the expression",
        }),
    }
}

/// A token, and where it began.
type Token = (usize, Lexeme);

/// A token.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Lexeme {
    /// `(`.
    Open,
    /// `)`.
    Close,
    /// An operator.
    Op(Op),
    /// `!` alone: not.
    Bang,
    /// A word or a quoted string.
    Word(Vec<u8>, bool),
    /// A regular expression, and whether it ignores case.
    Pattern(String, bool),
}

/// Split `text` into tokens.
fn tokens(text: &str) -> Result<Vec<Token>, ParseError> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        let two = bytes.get(at..at + 2).unwrap_or_default();
        let (lexeme, length) = match byte {
            b' ' | b'\t' | b'\n' => {
                at += 1;
                continue;
            }
            b'(' => (Lexeme::Open, 1),
            b')' => (Lexeme::Close, 1),
            _ if two == b"!=" => (Lexeme::Op(Op::Ne), 2),
            _ if two == b"!~" => (Lexeme::Op(Op::HasNot), 2),
            _ if two == b"<=" => (Lexeme::Op(Op::Le), 2),
            _ if two == b">=" => (Lexeme::Op(Op::Ge), 2),
            _ if two == b"==" => (Lexeme::Op(Op::Eq), 2),
            b'=' => (Lexeme::Op(Op::Eq), 1),
            b'<' => (Lexeme::Op(Op::Lt), 1),
            b'>' => (Lexeme::Op(Op::Gt), 1),
            b'~' => (Lexeme::Op(Op::Has), 1),
            b'!' => (Lexeme::Bang, 1),
            b'"' | b'\'' => quoted(bytes, at, byte)?,
            b'/' if matches!(out.last(), Some((_, Lexeme::Op(Op::Has | Op::HasNot)))) => {
                pattern(text, at)?
            }
            _ => {
                let end = bytes
                    .get(at..)
                    .unwrap_or_default()
                    .iter()
                    .position(|&b| {
                        matches!(
                            b,
                            b' ' | b'\t' | b'\n' | b'(' | b')' | b'=' | b'!' | b'<' | b'>' | b'~'
                        )
                    })
                    .map_or(bytes.len(), |end| at + end);
                (
                    Lexeme::Word(Vec::from(bytes.get(at..end).unwrap_or_default()), false),
                    end - at,
                )
            }
        };
        out.push((start, lexeme));
        at += length;
    }
    Ok(out)
}

/// A string in `quote`s from `at`, with `\` taking the next byte.
fn quoted(bytes: &[u8], at: usize, quote: u8) -> Result<(Lexeme, usize), ParseError> {
    let mut value = Vec::new();
    let mut place = at + 1;
    loop {
        match bytes.get(place) {
            None => {
                return Err(ParseError {
                    at,
                    why: "a quoted string that does not end",
                });
            }
            Some(&b'\\') => {
                if let Some(&next) = bytes.get(place + 1) {
                    if next != quote && next != b'\\' {
                        value.push(b'\\');
                    }
                    value.push(next);
                }
                place += 2;
            }
            Some(&byte) if byte == quote => break,
            Some(&byte) => {
                value.push(byte);
                place += 1;
            }
        }
    }
    Ok((Lexeme::Word(value, true), place + 1 - at))
}

/// A regular expression between slashes from `at`, `i` after it for any case.
/// `\/` is a slash; every other `\` is the expression's own.
fn pattern(text: &str, at: usize) -> Result<(Lexeme, usize), ParseError> {
    let mut value = String::new();
    let mut chars = text.get(at + 1..).unwrap_or_default().char_indices();
    while let Some((place, c)) = chars.next() {
        match c {
            '/' => {
                let end = at + 1 + place + 1;
                let rest = text.get(end..).unwrap_or_default();
                let fold = rest.starts_with('i');
                let after = rest.chars().nth(usize::from(fold));
                if after.is_some_and(|c| !c.is_whitespace() && c != ')') {
                    return Err(ParseError {
                        at: end,
                        why: "only `i` or a space may follow a regular expression's `/`; \
                              quote a value that begins with a slash",
                    });
                }
                return Ok((Lexeme::Pattern(value, fold), end - at + usize::from(fold)));
            }
            '\\' => match chars.next() {
                Some((_, '/')) => value.push('/'),
                Some((_, next)) => {
                    value.push('\\');
                    value.push(next);
                }
                None => value.push('\\'),
            },
            c => value.push(c),
        }
    }
    Err(ParseError {
        at,
        why: "a regular expression with no `/` at its end; quote a value that begins with a slash",
    })
}

/// A recursive-descent parser over tokens.
struct Parser {
    /// The tokens.
    tokens: Vec<Token>,
    /// The next one.
    at: usize,
}

impl Parser {
    /// Where the parser is, for an error.
    fn here(&self) -> usize {
        self.tokens.get(self.at).map_or(usize::MAX, |(at, _)| *at)
    }

    /// Whether the next token is the bare word `word`; takes it if so.
    fn keyword(&mut self, word: &[u8]) -> bool {
        let found = matches!(self.tokens.get(self.at), Some((_, Lexeme::Word(w, false))) if w.as_slice() == word);
        if found {
            self.at += 1;
        }
        found
    }

    /// `or`.
    fn or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.and()?;
        while self.keyword(b"or") || self.keyword(b"||") {
            left = left.or(self.and()?);
        }
        Ok(left)
    }

    /// `and`.
    fn and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.unary()?;
        while self.keyword(b"and") || self.keyword(b"&&") {
            left = Expr::And(Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    /// `unary`.
    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.keyword(b"not") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        match self.tokens.get(self.at) {
            Some((_, Lexeme::Bang)) => {
                self.at += 1;
                Ok(Expr::Not(Box::new(self.unary()?)))
            }
            Some((_, Lexeme::Open)) => {
                self.at += 1;
                let inner = self.or()?;
                match self.tokens.get(self.at) {
                    Some((_, Lexeme::Close)) => {
                        self.at += 1;
                        Ok(inner)
                    }
                    _ => Err(ParseError {
                        at: self.here(),
                        why: "a `(` with no `)`",
                    }),
                }
            }
            _ => self.test(),
        }
    }

    /// `test`.
    fn test(&mut self) -> Result<Expr, ParseError> {
        let at = self.here();
        let Some((_, Lexeme::Word(name, false))) = self.tokens.get(self.at).cloned() else {
            return Err(ParseError {
                at,
                why: "a field name was expected",
            });
        };
        let Some((_, Lexeme::Op(op))) = self.tokens.get(self.at + 1).cloned() else {
            return Err(ParseError {
                at,
                why: "a comparison was expected after the field name",
            });
        };
        let name = String::from_utf8_lossy(&name).into_owned();
        let test = match self.tokens.get(self.at + 2).cloned() {
            Some((_, Lexeme::Word(value, _))) => Test::field(&name, op, &value),
            Some((place, Lexeme::Pattern(text, fold))) => {
                let regex = Regex::new(&text, fold).map_err(|error| ParseError {
                    at: place + 1 + error.at,
                    why: error.why,
                })?;
                let mut test = Test::field(&name, op, text.as_bytes());
                if test.field == Selector::Priority {
                    return Err(ParseError {
                        at: place,
                        why: "a level is a name or a number, not a regular expression",
                    });
                }
                test.pattern = Some(Box::new(Pattern {
                    text: (text, fold),
                    regex,
                }));
                test
            }
            _ => {
                return Err(ParseError {
                    at,
                    why: "a value was expected after the comparison",
                });
            }
        };
        self.at += 3;
        Ok(Expr::Test(test))
    }
}

/// What `-p` takes: `P` (0 to P), `P..Q`, `unspecified`, or several of them
/// joined by commas (`-p err,unspecified`). A range never holds
/// `unspecified`: a record with no level is shown only when asked for.
///
/// # Errors
///
/// A word that names no level.
pub fn priority_range(text: &str) -> Result<Expr, String> {
    let bad = |word: &str| alloc::format!("{word}: not a priority");
    let mut all: Option<Expr> = None;
    for part in text.split(',').map(str::trim) {
        let test = |op, level: u8| {
            Expr::Test(Test::field(
                "priority",
                op,
                crate::record::level_name_or_number(level).as_bytes(),
            ))
        };
        let expr = if level(part) == Some(UNSPECIFIED) {
            test(Op::Eq, UNSPECIFIED)
        } else {
            let (low, high) = match part.split_once("..") {
                Some((from, to)) => (
                    level(from)
                        .filter(|&l| l != UNSPECIFIED)
                        .ok_or_else(|| bad(part))?,
                    level(to)
                        .filter(|&l| l != UNSPECIFIED)
                        .ok_or_else(|| bad(part))?,
                ),
                None => (0, level(part).ok_or_else(|| bad(part))?),
            };
            let (low, high) = (low.min(high), low.max(high));
            test(Op::Ge, low).and(test(Op::Le, high))
        };
        all = Some(match all {
            Some(before) => before.or(expr),
            None => expr,
        });
    }
    all.ok_or_else(|| bad(text))
}
