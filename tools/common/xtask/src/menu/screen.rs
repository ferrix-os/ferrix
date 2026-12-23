//! The menu on the screen: a list of everything there is to choose, the
//! reason of the one it stands on, and what each key does.

use super::choice::{Choice, GIVEN, builds, is_word};
use super::options::Options;
use crate::flags::{Built, FlagValue};

/// A key pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Key {
    /// Up.
    Up,
    /// Down.
    Down,
    /// To the value before.
    Left,
    /// To the next value.
    Right,
    /// A screen up.
    PageUp,
    /// A screen down.
    PageDown,
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Text: one key's, or what was pasted.
    Text(String),
}

impl Key {
    /// The key whose bytes a terminal sent; none for one the menu does not
    /// know, and for none.
    pub(super) fn read(bytes: &[u8]) -> Option<Key> {
        Some(match bytes {
            [] => return None,
            b"\x1b[A" | b"\x1bOA" => Key::Up,
            b"\x1b[B" | b"\x1bOB" => Key::Down,
            b"\x1b[C" | b"\x1bOC" => Key::Right,
            b"\x1b[D" | b"\x1bOD" => Key::Left,
            b"\x1b[5~" => Key::PageUp,
            b"\x1b[6~" => Key::PageDown,
            b"\r" | b"\n" => Key::Enter,
            // Control-C leaves as escape does: the terminal sends it as a
            // key while the menu has it.
            b"\x1b" | b"\x03" => Key::Escape,
            b"\x7f" | b"\x08" => Key::Backspace,
            [0x1b, ..] => return None,
            text => {
                let text = String::from_utf8_lossy(text).into_owned();
                if text.chars().any(char::is_control) {
                    return None;
                }
                Key::Text(text)
            }
        })
    }
}

/// What a key asks of the terminal's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Draw again.
    Stay,
    /// Write the file.
    Keep,
    /// Give the terminal back.
    Leave,
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// A heading, which is never stood on.
    Heading(&'static str),
    /// The profile.
    Profile,
    /// A build flag.
    Flag(String),
    /// A boot option.
    Boot(String),
    /// What the profile puts in the image, which is only shown.
    Image(String),
}

/// What is typed, and for what.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Typing {
    /// Nothing: keys move and choose.
    No,
    /// A boot option's value.
    Value(String),
    /// A word to find.
    Find(String),
}

/// Columns the names take.
const NAME: usize = 26;
/// Lines the reason under the list may take.
const REASON: usize = 5;
/// Lines beside the list and the reason: the title, two rules, what the
/// build is, what was just done, and the keys.
const FRAME: usize = 6;
/// The keys, under everything.
const KEYS: &str =
    " up/down move  left/right change  enter next/type  r reset  / find  s save  q quit";

/// The menu.
pub(super) struct Screen {
    options: Options,
    choice: Choice,
    /// The choice as it was last kept, to say when leaving would lose one.
    saved: Choice,
    rows: Vec<Row>,
    at: usize,
    top: usize,
    /// Lines the list had when last drawn.
    height: usize,
    typing: Typing,
    said: String,
    /// Whether leaving was asked for once with something not kept.
    leaving: bool,
}

impl Screen {
    /// The menu over `choice`.
    pub(super) fn new(options: Options, choice: Choice) -> Screen {
        let mut rows = vec![Row::Heading("Profile"), Row::Profile];
        rows.push(Row::Heading("Kernel (built in or left out)"));
        rows.extend(
            options
                .flags
                .iter()
                .map(|flag| Row::Flag(flag.name.clone())),
        );
        rows.push(Row::Heading("Boot options (read at each start)"));
        rows.extend(
            options
                .boot
                .iter()
                .map(|option| Row::Boot(option.name.clone())),
        );
        rows.push(Row::Heading("Image (set by the profile)"));
        rows.extend(options.image.iter().map(|key| Row::Image(key.name.clone())));
        Screen {
            options,
            saved: choice.clone(),
            choice,
            rows,
            at: 1,
            top: 0,
            height: 1,
            typing: Typing::No,
            said: String::new(),
            leaving: false,
        }
    }

    /// The choice as it stands.
    pub(super) fn choice(&self) -> &Choice {
        &self.choice
    }

    /// What there is to choose from.
    pub(super) fn options(&self) -> &Options {
        &self.options
    }

    /// The choice was kept in `file`.
    pub(super) fn kept(&mut self, file: &str) {
        self.saved = self.choice.clone();
        self.said = format!("kept in {file}");
    }

    /// The row stood on.
    fn row(&self) -> Row {
        self.rows.get(self.at).cloned().unwrap_or(Row::Profile)
    }

    /// Do what `key` asks.
    pub(super) fn press(&mut self, key: &Key) -> Outcome {
        if self.typing != Typing::No {
            self.typed(key);
            return Outcome::Stay;
        }
        let leaving = std::mem::take(&mut self.leaving);
        self.said.clear();
        match key {
            Key::Up => self.step(false, 1),
            Key::Down => self.step(true, 1),
            Key::PageUp => self.step(false, self.height),
            Key::PageDown => self.step(true, self.height),
            Key::Left => self.turn(false),
            Key::Right => self.turn(true),
            Key::Enter => self.enter(),
            Key::Backspace => {}
            Key::Escape => return self.leave(leaving),
            Key::Text(text) => match text.as_str() {
                "q" => return self.leave(leaving),
                "s" => return Outcome::Keep,
                "k" => self.step(false, 1),
                "j" => self.step(true, 1),
                "h" => self.turn(false),
                "l" | " " => self.turn(true),
                "r" => self.reset(),
                "/" => self.typing = Typing::Find(String::new()),
                _ => {}
            },
        }
        Outcome::Stay
    }

    /// Leave, unless something is not kept and this was not said before.
    fn leave(&mut self, said_before: bool) -> Outcome {
        if self.choice == self.saved || said_before {
            return Outcome::Leave;
        }
        self.leaving = true;
        "not saved: s saves, q again leaves without".clone_into(&mut self.said);
        Outcome::Stay
    }

    /// Move `by` rows that can be stood on, down or up.
    fn step(&mut self, down: bool, by: usize) {
        for _ in 0..by {
            let can = |at: &usize| !matches!(self.rows.get(*at), None | Some(Row::Heading(_)));
            let next = if down {
                (self.at + 1..self.rows.len()).find(can)
            } else {
                (0..self.at).rev().find(can)
            };
            let Some(next) = next else { return };
            self.at = next;
        }
    }

    /// The next value of the row stood on, or the one before.
    fn turn(&mut self, forward: bool) {
        match self.row() {
            Row::Heading(_) => {}
            Row::Image(_) => {
                "the profile sets this; choose another profile, or edit its file"
                    .clone_into(&mut self.said);
            }
            Row::Profile => {
                let names: Vec<String> = self
                    .options
                    .profiles
                    .iter()
                    .map(|profile| profile.name.clone())
                    .collect();
                if let Some(next) = beside(&names, &self.choice.profile, forward) {
                    self.take_profile(&next);
                }
            }
            Row::Flag(flag) => self.turn_flag(&flag, forward),
            Row::Boot(name) => self.turn_boot(&name, forward),
        }
    }

    /// Start again from the profile `name`, the boot options kept.
    fn take_profile(&mut self, name: &str) {
        let lost = self.choice.changed(&self.options).len();
        match Choice::of_profile(&self.options, name) {
            Ok(mut next) => {
                next.boot = std::mem::take(&mut self.choice.boot);
                self.choice = next;
                if lost > 0 {
                    self.said = format!("every flag is {name}'s again ({lost} had been changed)");
                }
            }
            Err(why) => self.said = why.to_string(),
        }
    }

    /// The next value of `flag` whose code is there and that goes with some
    /// choice of the others.
    fn turn_flag(&mut self, flag: &str, forward: bool) {
        let Some(declared) = self.options.file.flag(flag) else {
            return;
        };
        let values: Vec<String> = declared
            .values
            .iter()
            .filter(|value| builds(value))
            .map(|value| value.name.clone())
            .collect();
        let mut now = self.choice.flag(flag).unwrap_or_default().to_owned();
        for _ in 1..values.len().max(1) {
            let Some(next) = beside(&values, &now, forward) else {
                break;
            };
            if let Ok(also) = self.choice.set_flag(&self.options, flag, &next) {
                if !also.is_empty() {
                    self.said = format!("also changed, as it needs: {}", pairs(&also));
                }
                return;
            }
            now = next;
        }
        self.said = format!("{flag} has no other value that goes with a choice of the rest");
    }

    /// The next value of the boot option `name`, not given among them.
    fn turn_boot(&mut self, name: &str, forward: bool) {
        let Some(option) = self.options.boot_option(name) else {
            return;
        };
        if option.any && option.values.is_empty() {
            "press enter to type a value".clone_into(&mut self.said);
            return;
        }
        let mut values = vec![String::new()];
        if option.values.is_empty() {
            values.push(GIVEN.to_owned());
        }
        values.extend(option.values.iter().cloned());
        let now = self.choice.boot(name).unwrap_or_default().to_owned();
        // A typed value stands beside none of the list: start from its head.
        let next = beside(&values, &now, forward)
            .or_else(|| values.first().cloned())
            .unwrap_or_default();
        self.choice
            .set_boot(name, (!next.is_empty()).then_some(next.as_str()));
    }

    /// Enter: type a value where any word goes, else the next one.
    fn enter(&mut self) {
        if let Row::Boot(name) = self.row()
            && self.options.boot_option(&name).is_some_and(|o| o.any)
        {
            self.typing = Typing::Value(self.choice.boot(&name).unwrap_or_default().to_owned());
            return;
        }
        self.turn(true);
    }

    /// The row stood on, as the profile has it.
    fn reset(&mut self) {
        match self.row() {
            Row::Flag(flag) => {
                let usual = self.options.profile(&self.choice.profile).and_then(|p| {
                    let (_, value) = p.values.iter().find(|(name, _)| *name == flag)?;
                    Some(value.clone())
                });
                let Some(usual) = usual else { return };
                match self.choice.set_flag(&self.options, &flag, &usual) {
                    Ok(also) if also.is_empty() => {}
                    Ok(also) => {
                        self.said = format!("also changed, as it needs: {}", pairs(&also));
                    }
                    Err(why) => self.said = why.to_string(),
                }
            }
            Row::Boot(name) => self.choice.set_boot(&name, None),
            Row::Profile => {
                let name = self.choice.profile.clone();
                self.take_profile(&name);
            }
            Row::Image(_) | Row::Heading(_) => {}
        }
    }

    /// A key while something is typed.
    fn typed(&mut self, key: &Key) {
        let (Typing::Value(text) | Typing::Find(text)) = &mut self.typing else {
            return;
        };
        match key {
            Key::Text(more) => {
                text.push_str(more);
                return;
            }
            Key::Backspace => {
                let _ = text.pop();
                return;
            }
            Key::Escape => {
                self.typing = Typing::No;
                return;
            }
            Key::Enter => {}
            _ => return,
        }
        match std::mem::replace(&mut self.typing, Typing::No) {
            Typing::Value(value) => self.take_value(&value),
            Typing::Find(word) => self.find(&word),
            Typing::No => {}
        }
    }

    /// Give the boot option stood on the value typed; nothing typed takes it
    /// away.
    fn take_value(&mut self, value: &str) {
        let Row::Boot(name) = self.row() else { return };
        if value.is_empty() {
            self.choice.set_boot(&name, None);
        } else if is_word(value) {
            self.choice.set_boot(&name, Some(value));
        } else {
            "a value is one word, with no quote or backslash".clone_into(&mut self.said);
        }
    }

    /// Stand on the next row whose name or reason holds `word`.
    fn find(&mut self, word: &str) {
        let word = word.to_lowercase();
        if word.is_empty() {
            return;
        }
        let holds = |at: &usize| {
            self.rows.get(*at).is_some_and(|row| {
                let (name, _, why) = self.of(row);
                !matches!(row, Row::Heading(_))
                    && (name.to_lowercase().contains(&word) || why.to_lowercase().contains(&word))
            })
        };
        let found = (self.at + 1..self.rows.len())
            .chain(0..=self.at)
            .find(holds);
        match found {
            Some(at) => self.at = at,
            None => self.said = format!("nothing holds `{word}`"),
        }
    }

    /// A row's name, value and reason.
    fn of(&self, row: &Row) -> (String, String, String) {
        let reason = |list: &[super::options::Reason], name: &str| {
            list.iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.why.clone())
                .unwrap_or_default()
        };
        match row {
            Row::Heading(name) => ((*name).to_owned(), String::new(), String::new()),
            Row::Profile => (
                "profile".to_owned(),
                self.choice.profile.clone(),
                "what every flag starts from: max and fast are microkernels, desktop and present \
                 have the Linux layer in the kernel (docs/BUILD-FLAGS.md section 1). Choosing \
                 another gives every flag its value again."
                    .to_owned(),
            ),
            Row::Flag(name) => {
                let value = self.choice.flag(name).unwrap_or_default();
                let mut why = reason(&self.options.flags, name);
                if let Some(value) = self.options.file.flag(name).and_then(|f| f.value(value)) {
                    why = format!("{}. {why}", about(value));
                }
                (name.clone(), value.to_owned(), why)
            }
            Row::Boot(name) => {
                let value = match self.choice.boot(name) {
                    None => "-".to_owned(),
                    Some(GIVEN) => "given".to_owned(),
                    Some(value) => value.to_owned(),
                };
                let why = self
                    .options
                    .boot_option(name)
                    .map(|option| option.why.clone())
                    .unwrap_or_default();
                (name.clone(), value, why)
            }
            Row::Image(name) => {
                let value = self
                    .options
                    .profile(&self.choice.profile)
                    .and_then(|profile| profile.image.iter().find(|(key, _)| key == name))
                    .map_or_else(|| "-".to_owned(), |(_, value)| value.clone());
                (name.clone(), value, reason(&self.options.image, name))
            }
        }
    }

    /// The values a row has, the one it stands at in brackets.
    fn values(&self, row: &Row) -> String {
        let (list, now): (Vec<String>, String) = match row {
            Row::Flag(name) => (
                self.options.file.flag(name).map_or_else(Vec::new, |flag| {
                    flag.values.iter().map(|v| v.name.clone()).collect()
                }),
                self.choice.flag(name).unwrap_or_default().to_owned(),
            ),
            Row::Profile => (
                self.options
                    .profiles
                    .iter()
                    .map(|p| p.name.clone())
                    .collect(),
                self.choice.profile.clone(),
            ),
            Row::Boot(name) => {
                let mut list = vec!["-".to_owned()];
                if let Some(option) = self.options.boot_option(name) {
                    list.extend(option.values.iter().cloned());
                    if option.any {
                        list.push("any word".to_owned());
                    } else if option.values.is_empty() {
                        list.push("given".to_owned());
                    }
                }
                (list, self.of(row).1)
            }
            Row::Image(_) | Row::Heading(_) => return String::new(),
        };
        list.iter()
            .map(|value| {
                if *value == now {
                    format!("[{value}]")
                } else {
                    value.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
    }

    /// Whether a row is as its profile, or a start with no options, has it.
    fn is_usual(&self, row: &Row) -> bool {
        match row {
            Row::Flag(name) => !self
                .choice
                .changed(&self.options)
                .iter()
                .any(|(flag, _)| flag == name),
            Row::Boot(name) => self.choice.boot(name).is_none(),
            Row::Heading(_) | Row::Profile | Row::Image(_) => true,
        }
    }

    /// What this choice is: its claim, or that it has none, and what stands
    /// against it.
    fn standing(&self) -> String {
        let changed = self.choice.changed(&self.options).len();
        let build = match self.choice.resolved(&self.options) {
            Err(why) => format!("does not build: {why}"),
            Ok(_) if changed > 0 => format!(
                "your own kernel: {} with {changed} flag{} changed; may be built, carries no claim",
                self.choice.profile,
                if changed == 1 { "" } else { "s" }
            ),
            Ok(resolved) if resolved.level == "none" => {
                format!("profile {} unchanged; it carries no claim", resolved.base)
            }
            Ok(resolved) => format!(
                "profile {} unchanged, level {}",
                resolved.base, resolved.level
            ),
        };
        let outside = self.choice.not_permitted(&self.options);
        if outside.is_empty() {
            build
        } else {
            format!(
                "{build}; not among {}'s boot options: {}",
                self.choice.profile,
                outside.join(" ")
            )
        }
    }

    /// The screen, `rows` lines of at most `columns` characters.
    pub(super) fn draw(&mut self, rows: usize, columns: usize) -> Vec<String> {
        let reason = REASON.min(rows.saturating_sub(FRAME) / 2);
        self.height = rows.saturating_sub(FRAME + reason).max(1);
        if self.at <= self.top {
            // The heading above a row is shown with it, where there is room.
            self.top = self.at - usize::from(self.height > 1 && self.at > 0);
        } else if self.at >= self.top + self.height {
            self.top = self.at + 1 - self.height;
        }
        let mut lines = vec![format!(
            "\x1b[1m{}",
            fit(" Ferrix kernel configuration", columns)
        )];
        lines.push(rule(columns));
        for at in self.top..self.top + self.height {
            lines.push(
                self.rows
                    .get(at)
                    .map_or_else(String::new, |row| self.line(row, at == self.at, columns)),
            );
        }
        lines.push(rule(columns));
        let row = self.row();
        let mut about = vec![format!(" {}", self.values(&row))];
        about.extend(wrap(&self.of(&row).2, columns.saturating_sub(2)));
        if about.len() > reason && reason > 0 {
            about.truncate(reason);
            if let Some(last) = about.last_mut() {
                *last = format!("{} ...", fit(last, columns.saturating_sub(4)).trim_end());
            }
        }
        about.resize(reason, String::new());
        lines.extend(about.iter().map(|line| fit(line, columns)));
        lines.push(format!(
            "\x1b[1m{}",
            fit(&format!(" {}", self.standing()), columns)
        ));
        lines.push(fit(&self.bottom(), columns));
        lines.push(format!("\x1b[7m{}", pad(KEYS, columns)));
        lines
    }

    /// What was just done, or what is typed.
    fn bottom(&self) -> String {
        match &self.typing {
            Typing::No => format!(" {}", self.said),
            Typing::Value(text) => format!(" value: {text}_   enter takes it, empty removes it"),
            Typing::Find(text) => format!(" find: {text}_"),
        }
    }

    /// One row of the list.
    fn line(&self, row: &Row, here: bool, columns: usize) -> String {
        if let Row::Heading(name) = row {
            return format!("\x1b[1;36m{}", fit(&format!(" {name}"), columns));
        }
        let (name, value, _) = self.of(row);
        let mark = if self.is_usual(row) { ' ' } else { '*' };
        let text = format!("  {mark} {name:<NAME$} {value}");
        if here {
            format!("\x1b[7m{}", pad(&text, columns))
        } else {
            fit(&text, columns)
        }
    }
}

/// What a value of a flag is, in a few words: whether it can stand in a
/// claimed kernel, and whether all of it is built.
fn about(value: &FlagValue) -> String {
    let claim = if value.allows.iter().all(|level| level == "none") {
        "Only without a claim"
    } else {
        "Allowed in a claimed kernel"
    };
    let built = match value.built {
        Built::Yes => String::new(),
        Built::StandIn => format!(
            "; for now builds the code of {}",
            value.stands_in.as_deref().unwrap_or("another value")
        ),
        Built::AdHoc => "; built in part, for trying out".to_owned(),
        Built::No => format!("; not built until {}", value.lands),
    };
    let on = value
        .built_on
        .as_ref()
        .map_or_else(String::new, |on| format!("; for {}", on.join(", ")));
    format!("{claim}{built}{on}")
}

/// The value after `now` in `values`, or before it, round the ends; none
/// where `now` is not among them.
fn beside(values: &[String], now: &str, forward: bool) -> Option<String> {
    let at = values.iter().position(|value| value == now)?;
    let step = if forward { 1 } else { values.len() - 1 };
    values.get((at + step) % values.len()).cloned()
}

/// `flag=value`s, listed.
fn pairs(list: &[(String, String)]) -> String {
    list.iter()
        .map(|(flag, value)| format!("{flag}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A line across.
fn rule(columns: usize) -> String {
    "-".repeat(columns)
}

/// `text`, no longer than `columns` characters.
fn fit(text: &str, columns: usize) -> String {
    text.chars().take(columns).collect()
}

/// `text`, exactly `columns` characters.
fn pad(text: &str, columns: usize) -> String {
    format!("{:<columns$}", fit(text, columns))
}

/// `text` in lines of at most `columns` characters after a space, broken
/// between words.
fn wrap(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + word.chars().count() >= columns {
            lines.push(std::mem::take(&mut line));
        }
        line.push(' ');
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests;
