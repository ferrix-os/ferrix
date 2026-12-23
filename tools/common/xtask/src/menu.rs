//! `cargo xtask menuconfig`: choose a kernel's build flags and boot options in
//! the terminal, as Linux's `make menuconfig` does, and keep the choice in a
//! file that `--kernel-config FILE` builds.
//!
//! * [`options`] reads what there is to choose from the files that declare it:
//!   `tools/common/data/build-flags.toml` and the profiles. Nothing is listed
//!   here a second time, so an option added there is in the menu.
//! * [`choice`] is one choice of all of it, what choosing a value changes
//!   besides, and the file it is kept in.
//! * [`screen`] is the list on the screen, as lines of text, and what a key does.
//! * this file is the command and the terminal.
//!
//! **What the menu is trusted with.** Nothing. The file it writes stands for
//! the words `--kernel-profile`, `--set` and `--kernel-option` on the command
//! line ([`expand`] puts them there before the arguments are read), so what it
//! chose goes through the same resolver, refusals and boot line as a choice
//! typed by hand (`docs/BUILD-FLAGS.md` rules 5 and 6). No command reads the
//! file unless it is named, so a file left behind changes no gate's build.

mod choice;
mod options;
mod screen;

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use self::choice::Choice;
use self::options::Options;
use self::screen::{Key, Outcome, Screen};
use crate::args::Args;
use crate::task::Task;
use crate::{Error, Result, paths};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: COMMAND,
    help_at: 194,
    help: &[
        "menuconfig    Choose the kernel's profile, build flags and boot options in the terminal and keep them",
        "              in build/kernel.toml, or --kernel-config FILE; build it with --kernel-config FILE",
    ],
    run: |_, args| command(args),
}];

/// The command's name.
const COMMAND: &str = "menuconfig";

/// The option that names a kept choice.
const OPTION: &str = "--kernel-config";

/// Where a choice is kept when the command line names no file, from the
/// workspace's root.
const DEFAULT_FILE: &str = "build/kernel.toml";

/// The screen's size where the terminal does not say.
const DEFAULT_SIZE: (usize, usize) = (24, 80);

/// The command line with each `--kernel-config FILE` followed by the words
/// the file stands for. `menuconfig` itself writes the file, so its command
/// line is left alone.
///
/// # Errors
///
/// A file that cannot be read or does not hold together; two of them; and a
/// `--kernel-profile` beside one, whose flags were chosen for its own.
pub(crate) fn expand(raw: impl Iterator<Item = String>) -> Result<Vec<String>> {
    let words: Vec<String> = raw.collect();
    let named = words.iter().filter(|word| *word == OPTION).count();
    if named == 0 || words.iter().any(|word| word == COMMAND) {
        return Ok(words);
    }
    if named > 1 {
        return Err(Error::new(format!("{OPTION} is given once")));
    }
    if words.iter().any(|word| word == "--kernel-profile") {
        return Err(Error::new(format!(
            "{OPTION} names its own profile: give it or --kernel-profile, not both"
        )));
    }
    let options = Options::load()?;
    let mut out = Vec::new();
    let mut items = words.into_iter();
    while let Some(word) = items.next() {
        let is_file = word == OPTION;
        out.push(word);
        if !is_file {
            continue;
        }
        let Some(file) = items.next() else {
            return Err(Error::new(format!("{OPTION} wants a file")));
        };
        let choice = Choice::read(&options, Path::new(&file))?;
        out.push(file);
        out.extend(choice.words(&options));
    }
    Ok(out)
}

/// `cargo xtask menuconfig`.
fn command(args: &Args) -> Result<()> {
    let file = args
        .kernel_config
        .as_ref()
        .map_or_else(|| paths::workspace_root().join(DEFAULT_FILE), PathBuf::from);
    let options = Options::load()?;
    let choice = if file.exists() {
        Choice::read(&options, &file)?
    } else {
        let profile = args
            .kernel_profile
            .as_deref()
            .unwrap_or(crate::flags::DEFAULT_PROFILE);
        Choice::of_profile(&options, profile)?
    };
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(Error::new(format!(
            "{COMMAND} needs a terminal; without one, write {} by hand or use --kernel-profile and \
             --set",
            file.display()
        )));
    }
    let mut screen = Screen::new(options, choice);
    let kept = {
        let mut terminal = Terminal::open()?;
        converse(&mut screen, &mut terminal, &file)?
    };
    if kept {
        println!("kept in {}", file.display());
        println!("build it: cargo xtask build {OPTION} {}", file.display());
        println!("run it:   cargo xtask run {OPTION} {}", file.display());
    } else {
        println!("nothing was changed on disk");
    }
    Ok(())
}

/// Draw, take a key, until the screen is left. Whether the choice was kept.
fn converse(screen: &mut Screen, terminal: &mut Terminal, file: &Path) -> Result<bool> {
    let mut kept = false;
    let mut shown = Vec::new();
    loop {
        let (rows, columns) = terminal.size();
        let lines = screen.draw(rows, columns);
        if lines != shown {
            terminal.show(&lines)?;
            shown = lines;
        }
        let Some(key) = terminal.key()? else { continue };
        match screen.press(&key) {
            Outcome::Stay => {}
            Outcome::Keep => {
                screen.choice().write(screen.options(), file)?;
                kept = true;
                screen.kept(&file.display().to_string());
            }
            Outcome::Leave => return Ok(kept),
        }
    }
}

/// The terminal, taken from line editing for as long as this lives and given
/// back as it was, on an error's way out too.
///
/// Through `stty` rather than `tcsetattr`, for `serial.rs`'s reason: no
/// dependency and no hand-written binding a platform.
struct Terminal {
    /// What `stty -g` said of it before.
    before: String,
}

impl Terminal {
    /// Take the terminal: keys as they are pressed, unechoed, on its second
    /// screen, so what was on it comes back.
    fn open() -> Result<Terminal> {
        let before = stty(&["-g"])?.trim().to_owned();
        let terminal = Terminal { before };
        // A read waits two tenths of a second at most, so a lone escape is
        // told from an arrow and a resized terminal is drawn again.
        let _ = stty(&[
            "-icanon", "-echo", "-isig", "-ixon", "-icrnl", "min", "0", "time", "2",
        ])?;
        put("\x1b[?1049h\x1b[?25l")?;
        Ok(terminal)
    }

    /// Its size, in rows and columns.
    fn size(&self) -> (usize, usize) {
        let _ = self;
        stty(&["size"])
            .ok()
            .and_then(|said| {
                let (rows, columns) = said.trim().split_once(' ')?;
                Some((rows.parse().ok()?, columns.parse().ok()?))
            })
            .filter(|&(rows, columns)| rows > 0 && columns > 0)
            .unwrap_or(DEFAULT_SIZE)
    }

    /// Put `lines` on the screen, in place of what was there.
    fn show(&mut self, lines: &[String]) -> Result<()> {
        let _ = self;
        let mut text = String::from("\x1b[H");
        for (at, line) in lines.iter().enumerate() {
            if at > 0 {
                text.push_str("\r\n");
            }
            text.push_str(line);
            text.push_str("\x1b[0m\x1b[K");
        }
        text.push_str("\x1b[J");
        put(&text)
    }

    /// The next key, or none when the wait ran out.
    fn key(&mut self) -> Result<Option<Key>> {
        let _ = self;
        let mut bytes = [0_u8; 32];
        let read = std::io::stdin()
            .lock()
            .read(&mut bytes)
            .map_err(|error| Error::new(format!("reading the terminal: {error}")))?;
        Ok(bytes.get(..read).and_then(Key::read))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = put("\x1b[?25h\x1b[?1049l");
        let _ = stty(&[&self.before]);
    }
}

/// Write `text` to the terminal at once.
fn put(text: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| Error::new(format!("writing to the terminal: {error}")))
}

/// Run `stty` on this program's terminal, and what it said.
fn stty(arguments: &[&str]) -> Result<String> {
    let output = Command::new("stty")
        .args(arguments)
        .stdin(Stdio::inherit())
        .output()
        .map_err(|error| Error::new(format!("running stty: {error}")))?;
    if !output.status.success() {
        return Err(Error::new(format!(
            "stty {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
