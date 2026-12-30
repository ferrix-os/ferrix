//! The reader: `lode`, or `journalctl` through a link, started from a shell
//! (`docs/LOGGING.md` §9).
//!
//! It reads the segment files itself, as journalctl does; nothing it does
//! waits on the service. Its arguments come from `/proc/self/cmdline`, since
//! a native program's entry is given its bootstrap register, not `argv`.

use alloc::string::String;
use alloc::vec::Vec;

use ferrix_lode_core::filter::{self, Expr, Op, Test};
use ferrix_lode_core::format::{self, Output};
use ferrix_lode_core::ingest;
use ferrix_lode_core::record::{Record, UNSPECIFIED};
use ferrix_lode_core::regex::{self, Regex};
use ferrix_lode_core::segment::{self, Header};
use ferrix_lode_core::summary::Summary;
use ferrix_lode_core::time::{self, Civil, Zone};
use ferrix_lode_core::{console, cursor};

use crate::admin::Vacuum;
use crate::store::{self, Dir, Segment};
use crate::{sys, zone};
use ferrix_lode_core::retention::{size_bytes, span_seconds};

/// What `lode --help` says.
const HELP: &str = "\
lode [OPTIONS...] [FIELD=VALUE...]   read the log (also as journalctl)
lode mark TEXT...                    write a mark into the log
lode verify [--kernel] [-b ...]      check the store
lode rotate                          seal every class's segment, begin new ones
lode session begin ID seat=S uid=U pid=P scope=SCOPE unit=UNIT token=HEX
lode session end ID                  what a seat's owner tells lode (root's)
COMMAND | lode cat [-t ID] [-p PRIO] [--journal] [--tee FILE] [--echo]
                                     its lines into the log, as systemd-cat's; --tee also
                                     to FILE, --echo also to standard output
lode bench RECORDS [DIR]             time a unit's last 50 lines with and without summaries
lode upload-stub PORT FILE           a collector on 127.0.0.1:PORT that keeps what it is sent (a test peer)
lode provide-stub TOKEN [SEAT]       a screenshot provider that sends a 2x2 picture (a test peer)
lode fault-stub                      read address 0 and be ended by the kernel (a test peer)
lode delete --where EXPR [-b ...]    remove the matching records (root's)
lode levels [-b ...] [filters]       records with no level, and with a guessed one, per source
lode top [-b ...] [-n ROWS] [filters]
                                     who wrote most this boot: records, bytes, share per source
lode top --live [SECONDS]            who writes most now, per second, every SECONDS (2)
lode alerts                          follow the alerts lode says (`alert` rules)
lode events                          the kinds of event and whether each is on (events.conf)
lode tombstones [-b ...]             the crashes' tombstones, a line each
lode tombstone SEQ|CURSOR [-b ...]   one whole: the crash, its last lines, its screenshot, its parts
lode blob ID [-o FILE]               a blob's bytes (a screenshot, a backtrace) by its id
lode snapshot PID [-n N] [--reason TEXT]
                                     what a process is doing, into the log: every thread's state,
                                     system call, wait and signals, its descriptors, its last lines
lode follow FILE [-t ID] [--from-start] [--until-pid PID]
                                     a file a program writes, into the log as it grows
lode reload                          read the rules, alerts and events again (root's)

  -b, --boot[=ID|N]      a boot: 0 or none this one, -1 the one before, or its id
      --list-boots       the boots the store holds
  -k, --dmesg            the kernel's own records
  -u, --unit UNIT        a unit's records (globs; 'name' is name.service);
                         UNIT@last its current or last run, @-1 the one before, @ID one run
  -I, --invocation=last|-N|ID   which run of the -u unit
  -t, --identifier ID    a program's records;  -T ID leaves one out
  -s, --session ID       a session's records
  -p, --priority P[..Q]  at most P (a level's name or number), or P to Q; never a
                         record with no level unless asked: -p err,unspecified
  -g, --grep REGEX       records whose message matches REGEX (any case if it is all lower
                         case; --case-sensitive[=yes|no] says otherwise)
      --user-unit UNIT   a user unit's records (_SYSTEMD_USER_UNIT, USER_UNIT)
  -S, --since TIME       -U, --until TIME (now, today, -5min, 2026-10-23 14:01, @EPOCH)
      --since-mark TEXT  --until-mark TEXT: between the latest `lode mark`s that match
      --around TEXT DUR  every record within DUR (30s, 2min) of one whose message has TEXT
      --where EXPR       the filter language: unit = \"hyprix*\" and not priority > warning
  -n, --lines N          the last N;  -r, --reverse newest first
  -f, --follow           go on printing what is stored after
  -o, --output FORMAT    human short short-full short-iso short-iso-precise short-precise
                         short-monotonic short-unix with-unit cat json json-pretty json-seq
                         json-sse export verbose
  -F, --field FIELD      every value FIELD has in the records chosen;  -N, --fields every field name
      --disk-usage       what the store takes on disk
      --vacuum-size=SIZE --vacuum-time=TIME --vacuum-files=N   remove the oldest sealed segments (root's)
      level SERVICE LEVEL --for 60s   temporary local interest (root, 1s..10m)
      level SERVICE reset             restore default verbosity
      --flush            move the RAM tier to /var/log/journal (root's);  --sync  write all now
      --rotate           seal every segment and begin new ones (root's)
      --after-cursor C   after the record C names;  --show-cursor prints the last's
  -D, --directory DIR    read DIR instead of /var/log/journal and /run/log/journal
      --utc              times in UTC
";

/// The options of a read.
#[derive(Debug, Default)]
pub(crate) struct Options {
    /// `-b`: the boot asked for, as written; `Some("")` for this one.
    pub(crate) boot: Option<String>,
    /// `--list-boots`.
    pub(crate) list_boots: bool,
    /// What every record must match.
    pub(crate) expr: Option<Expr>,
    /// `FIELD=VALUE` arguments, grouped by `+`.
    pub(crate) matches: Vec<Vec<(String, Vec<u8>)>>,
    /// `-g`, as written.
    pub(crate) grep_text: Option<String>,
    /// `-g`, compiled once the case is known.
    pub(crate) grep: Option<Regex>,
    /// `--case-sensitive`: `None` for journalctl's smart case.
    pub(crate) case_sensitive: Option<bool>,
    /// `-F`.
    pub(crate) field: Option<String>,
    /// `-N`.
    pub(crate) fields: bool,
    /// `--disk-usage`.
    pub(crate) disk_usage: bool,
    /// `--vacuum-size`, `--vacuum-time` (seconds), `--vacuum-files`.
    pub(crate) vacuum: Vacuum,
    /// `--flush`, `--sync` or `--rotate`.
    pub(crate) ask: Option<crate::control::Request>,
    /// `--since`, `--until`, as written.
    pub(crate) since: Option<String>,
    /// `--until`.
    pub(crate) until: Option<String>,
    /// `--since-mark`, `--until-mark`.
    pub(crate) since_mark: Option<Vec<u8>>,
    /// `--until-mark`.
    pub(crate) until_mark: Option<Vec<u8>>,
    /// `--around TEXT DURATION`.
    pub(crate) around: Option<(Vec<u8>, u64)>,
    /// `-n`.
    pub(crate) lines: Option<usize>,
    /// `-r`.
    pub(crate) reverse: bool,
    /// `-f`.
    pub(crate) follow: bool,
    /// `-o`.
    pub(crate) output: Option<Output>,
    /// `--after-cursor`.
    pub(crate) after: Option<u64>,
    /// `--show-cursor`.
    pub(crate) show_cursor: bool,
    /// `-D`.
    pub(crate) directory: Option<Vec<u8>>,
    /// `--utc`.
    pub(crate) utc: bool,
    /// `verify --kernel`.
    pub(crate) kernel_gaps: bool,
    /// `lode levels`: the level table instead of the records.
    pub(crate) levels: bool,
    /// `-u UNIT@WHICH`, `--invocation WHICH`: a run of a unit, as written.
    pub(crate) invocation: Option<(String, String)>,
    /// The last `-u` given, for `--invocation`.
    pub(crate) last_unit: Option<String>,
}

impl Options {
    /// A copy of the options, for a read narrowed further.
    fn clone_selection(&self) -> Options {
        Options {
            boot: self.boot.clone(),
            list_boots: self.list_boots,
            expr: self.expr.clone(),
            matches: self.matches.clone(),
            grep_text: self.grep_text.clone(),
            grep: self.grep.clone(),
            case_sensitive: self.case_sensitive,
            field: self.field.clone(),
            fields: self.fields,
            disk_usage: self.disk_usage,
            vacuum: self.vacuum,
            ask: self.ask,
            since: self.since.clone(),
            until: self.until.clone(),
            since_mark: self.since_mark.clone(),
            until_mark: self.until_mark.clone(),
            around: self.around.clone(),
            lines: self.lines,
            reverse: self.reverse,
            follow: self.follow,
            output: self.output,
            after: self.after,
            show_cursor: self.show_cursor,
            directory: self.directory.clone(),
            utc: self.utc,
            kernel_gaps: self.kernel_gaps,
            levels: self.levels,
            invocation: None,
            last_unit: self.last_unit.clone(),
        }
    }
}

/// The primary linuxd publishes this transport only under personality=user.
/// An absent node selects the existing local daemon. Permission and transport
/// errors never cause a second attempt through a different authority.
fn native_level(name: &str, change: Option<ferrix_rt::interest::Change>) -> Option<i32> {
    use ferrix_rt::interest::SOURCES;
    let source = SOURCES.iter().position(|&s| s == name)?;
    let fd = match sys::open(
        b"/proc/ferrix-lode-interest",
        if change.is_some() {
            sys::O_WRONLY
        } else {
            sys::O_RDONLY
        },
    ) {
        Ok(fd) => fd,
        Err(sys::Errno(2)) => return None,
        Err(e) => {
            complain(&alloc::format!(
                "native INTEREST unavailable (errno {})",
                e.0
            ));
            return Some(1);
        }
    };
    let ok = if let Some(c) = change {
        let [lo, hi] = u16::try_from(c.seconds).unwrap_or_default().to_le_bytes();
        let data = [
            b'L',
            b'V',
            1,
            u8::try_from(source).unwrap_or(u8::MAX),
            c.level,
            lo,
            hi,
        ];
        if sys::write(fd, &data) == Ok(data.len()) {
            out(b"queued native INTEREST\n");
            true
        } else {
            false
        }
    } else {
        let mut levels = [0; SOURCES.len()];
        if sys::read(fd, &mut levels) == Ok(levels.len()) {
            let text = match levels.get(source) {
                Some(4) => Some("warning"),
                Some(5) => Some("notice"),
                Some(6) => Some("info"),
                Some(7) => Some("debug"),
                _ => None,
            };
            if let Some(level) = text {
                out(alloc::format!("{name} {level} (queued policy)\n").as_bytes());
            }
            text.is_some()
        } else {
            false
        }
    };
    sys::close(fd);
    if !ok {
        complain("native INTEREST failed or busy");
    }
    Some(i32::from(!ok))
}

/// Query or set the local producer lease through Lode.
fn change_level(rest: &[String]) -> i32 {
    use ferrix_rt::interest::Change;
    if let [_, name] = rest {
        let Some(&source) = ferrix_rt::interest::SOURCES.iter().find(|&&s| s == name) else {
            return usage("unknown service");
        };
        if let Some(status) = native_level(source, None) {
            return status;
        }
        let mut stream = ferrix_rt::log::Watch::new(source);
        for _ in 0..10 {
            stream.tick(ferrix_rt::monotonic_nanos().unwrap_or_default());
            if stream.received() {
                use ferrix_rt::log::{Level, enabled};
                let level = if enabled(Level::Debug) {
                    "debug"
                } else if enabled(Level::Info) {
                    "info"
                } else if enabled(Level::Notice) {
                    "notice"
                } else {
                    "warning"
                };
                out(alloc::format!("{source} {level}\n").as_bytes());
                return 0;
            }
            sys::sleep_ms(100);
        }
        complain("no authenticated INTEREST response");
        return 1;
    }
    let change = match rest {
        [_, name, level, flag, span] if flag == "--for" && level != "reset" => {
            Change::parse(name, level, span)
        }
        [_, name, reset] if reset == "reset" => Change::parse(name, "reset", "0s"),
        _ => None,
    };
    let Some(change) = change else {
        return usage(
            "level {net|ahci|nvme|usbhid} {warning|notice|info|debug} --for 1s..10m, or reset",
        );
    };
    if let Some(name) = rest.get(1)
        && let Some(status) = native_level(name, Some(change))
    {
        return status;
    }
    crate::admin::ask(&Options {
        ask: Some(crate::control::Request::Level(change)),
        ..Options::default()
    })
}

/// Run the reader; the exit status.
pub(crate) fn run() -> i32 {
    let args = arguments();
    let mut rest: &[String] = args.get(1..).unwrap_or_default();
    match rest.first().map(String::as_str) {
        Some("mark") => return mark(rest.get(1..).unwrap_or_default()),
        Some("rotate") => return rotate(),
        Some("session") => return announce(rest.get(1..).unwrap_or_default()),
        Some("cat") => return crate::cat::cat(rest.get(1..).unwrap_or_default()),
        Some("bench") => return bench(rest.get(1..).unwrap_or_default()),
        Some("top") => return crate::top::top(rest.get(1..).unwrap_or_default()),
        Some("alerts") => return crate::top::alerts(),
        Some("events") => return events(),
        Some("tombstones") => return crate::crashes::list(rest.get(1..).unwrap_or_default()),
        Some("tombstone") => return crate::crashes::show(rest.get(1..).unwrap_or_default()),
        Some("blob") => return crate::crashes::blob(rest.get(1..).unwrap_or_default()),
        Some("snapshot") => return crate::snapshot::snapshot(rest.get(1..).unwrap_or_default()),
        Some("follow") => return crate::snapshot::follow(rest.get(1..).unwrap_or_default()),
        Some("crashd") => return crate::crashd::run(),
        Some("pstore-fetch") => return crate::pstore::fetch(),
        Some("reload") => {
            return crate::admin::ask(&Options {
                ask: Some(crate::control::Request::Reload),
                ..Options::default()
            });
        }
        Some("fault-stub") => sys::fault_now(),
        Some("provide-stub") => return provide_stub(rest.get(1..).unwrap_or_default()),
        Some("upload-stub") => return crate::upload::stub(rest.get(1..).unwrap_or_default()),
        Some("level") => return change_level(rest),
        Some("levels") => {
            return match parse(rest.get(1..).unwrap_or_default()) {
                Ok(mut options) => {
                    options.levels = true;
                    options.lines = None;
                    options.follow = false;
                    show(&options)
                }
                Err(why) => usage(&why),
            };
        }
        Some("delete") => {
            return match parse(rest.get(1..).unwrap_or_default()) {
                Ok(options) => delete(&options),
                Err(why) => usage(&why),
            };
        }
        // Under a user kernel, where init has no channel to start it with.
        Some("serve") if rest.get(1).is_some_and(|word| word == "--linux") => {
            return crate::serve(None);
        }
        Some("serve") => {
            complain("lode: `serve` is the service, which init starts (lode.service)");
            return 1;
        }
        Some("verify") => {
            rest = rest.get(1..).unwrap_or_default();
            return match parse(rest) {
                Ok(mut options) => {
                    let _ = options.output.get_or_insert(Output::Human);
                    verify(&options)
                }
                Err(why) => usage(&why),
            };
        }
        _ => {}
    }
    match parse(rest) {
        Ok(options) if options.list_boots => list_boots(&options),
        Ok(options) if options.ask.is_some() => crate::admin::ask(&options),
        Ok(options) if options.disk_usage => crate::admin::disk_usage(&options),
        Ok(options) if options.vacuum.any() => crate::admin::vacuum(&options),
        Ok(options) if options.field.is_some() || options.fields => {
            crate::admin::field_values(&options)
        }
        Ok(options) => show(&options),
        Err(why) if why.is_empty() => {
            out(HELP.as_bytes());
            0
        }
        Err(why) => usage(&why),
    }
}

/// The process's arguments, from `/proc/self/cmdline`.
fn arguments() -> Vec<String> {
    let bytes = sys::read_small(b"/proc/self/cmdline").unwrap_or_default();
    let mut args: Vec<String> = bytes
        .split(|&byte| byte == 0)
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect();
    if args.last().is_some_and(String::is_empty) {
        let _ = args.pop();
    }
    args
}

/// Say `why` and how to ask for help; status 2.
pub(crate) fn usage(why: &str) -> i32 {
    complain(&alloc::format!("lode: {why}\nTry 'lode --help'."));
    2
}

/// A line on standard error.
pub(crate) fn complain(text: &str) {
    let _ = sys::write_all(2, text.as_bytes());
    let _ = sys::write_all(2, b"\n");
}

/// Bytes on standard output; a reader that went away ends lode quietly.
pub(crate) fn out(bytes: &[u8]) {
    if sys::write_all(1, bytes).is_err() {
        ferrix_rt::exit(0);
    }
}

/// The arguments, taken one at a time.
struct Words<'a> {
    /// All of them.
    args: &'a [String],
    /// The next.
    at: usize,
}

impl<'a> Words<'a> {
    /// The next argument.
    fn next(&mut self) -> Option<&'a String> {
        let word = self.args.get(self.at)?;
        self.at += 1;
        Some(word)
    }

    /// The next argument, if `take` wants it.
    fn next_if(&mut self, take: impl Fn(&str) -> bool) -> Option<&'a String> {
        let word = self.args.get(self.at).filter(|word| take(word))?;
        self.at += 1;
        Some(word)
    }
}

/// An option's value: given with `=`, or the next argument.
fn value(
    flag: &str,
    inline: Option<&str>,
    words: &mut Words<'_>,
    what: &str,
) -> Result<String, String> {
    match inline {
        Some(value) => Ok(String::from(value)),
        None => words
            .next()
            .cloned()
            .ok_or_else(|| alloc::format!("{flag} needs {what}")),
    }
}

/// Read the arguments. `Err("")` asks for the help text.
pub(crate) fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut words = Words { args, at: 0 };
    let mut group: Vec<(String, Vec<u8>)> = Vec::new();
    while let Some(arg) = words.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (arg.as_str(), None),
        };
        if selection(&mut options, flag, inline, &mut words)?
            || narrowing(&mut options, flag, inline, &mut words)?
            || presentation(&mut options, flag, inline, &mut words)?
        {
            continue;
        }
        if flag == "+" {
            options.matches.push(core::mem::take(&mut group));
        } else if let Some((name, value)) = arg.split_once('=')
            && !arg.starts_with('-')
        {
            group.push((String::from(name), Vec::from(value.as_bytes())));
        } else {
            return Err(alloc::format!("{arg}: an option lode does not know"));
        }
    }
    if !group.is_empty() {
        options.matches.push(group);
    }
    if let Some(text) = &options.grep_text {
        // journalctl's smart case: a pattern with no upper-case letter
        // ignores case, unless --case-sensitive says.
        let fold = options
            .case_sensitive
            .map_or_else(|| !regex::has_upper(text), |sensitive| !sensitive);
        options.grep = Some(
            Regex::new(text, fold)
                .map_err(|error| alloc::format!("-g {}", regex::show_error(text, &error)))?,
        );
    }
    Ok(options)
}

/// The options that choose records. Answers whether `flag` was one.
fn selection(
    options: &mut Options,
    flag: &str,
    inline: Option<&str>,
    words: &mut Words<'_>,
) -> Result<bool, String> {
    match flag {
        "-h" | "--help" => return Err(String::new()),
        "-b" | "--boot" => {
            let given = inline
                .map(String::from)
                .or_else(|| words.next_if(is_boot_word).cloned());
            options.boot = Some(given.unwrap_or_default());
        }
        "--list-boots" => options.list_boots = true,
        "-k" | "--dmesg" => {
            let _ = options.boot.get_or_insert_with(String::new);
            add(
                &mut options.expr,
                Expr::Test(Test::field("_TRANSPORT", Op::Eq, b"kernel")),
            );
        }
        "-u" | "--unit" => {
            let given = value(flag, inline, words, "a unit")?;
            let (unit, which) = split_invocation(&given);
            if let Some(which) = which {
                options.invocation = Some((String::from(unit), String::from(which)));
            }
            options.last_unit = Some(String::from(unit));
            add(&mut options.expr, unit_expr(unit));
        }
        "-t" | "--identifier" => {
            let id = value(flag, inline, words, "an identifier")?;
            add(
                &mut options.expr,
                Expr::Test(Test::field("id", Op::Eq, id.as_bytes())),
            );
        }
        "-T" | "--exclude-identifier" => {
            let id = value(flag, inline, words, "an identifier")?;
            add(
                &mut options.expr,
                Expr::Test(Test::field("id", Op::Ne, id.as_bytes())),
            );
        }
        "-s" | "--session" => {
            let id = value(flag, inline, words, "a session id")?;
            add(
                &mut options.expr,
                Expr::Test(Test::field("session", Op::Eq, id.as_bytes())),
            );
        }
        "-p" | "--priority" => add(
            &mut options.expr,
            filter::priority_range(&value(flag, inline, words, "a priority")?)?,
        ),
        "-g" | "--grep" => options.grep_text = Some(value(flag, inline, words, "a pattern")?),
        "-S" | "--since" => options.since = Some(value(flag, inline, words, "a time")?),
        "-U" | "--until" => options.until = Some(value(flag, inline, words, "a time")?),
        "--since-mark" => {
            options.since_mark = Some(value(flag, inline, words, "a mark")?.into_bytes());
        }
        "--until-mark" => {
            options.until_mark = Some(value(flag, inline, words, "a mark")?.into_bytes());
        }
        "--around" => {
            let text = value(flag, inline, words, "a pattern and a duration")?;
            let span = value(flag, None, words, "a duration")?;
            let micros = duration(&span).ok_or_else(|| alloc::format!("{span}: not a duration"))?;
            options.around = Some((text.into_bytes(), micros));
        }
        "--where" => {
            let text = value(flag, inline, words, "an expression")?;
            let expr = filter::parse(&text)
                .map_err(|error| alloc::format!("--where: {} at byte {}", error.why, error.at))?;
            add(&mut options.expr, expr);
        }
        "--after-cursor" | "--cursor" => {
            let text = value(flag, inline, words, "a cursor")?;
            options.after =
                Some(cursor::seqnum(&text).ok_or_else(|| alloc::format!("{text}: not a cursor"))?);
        }
        "-D" | "--directory" => {
            options.directory = Some(value(flag, inline, words, "a directory")?.into_bytes());
        }
        "--kernel" => options.kernel_gaps = true,
        _ => return Ok(false),
    }
    Ok(true)
}

/// The options that narrow a selection further: a unit's run, the
/// case of `-g`, a user unit. Answers whether `flag` was one.
fn narrowing(
    options: &mut Options,
    flag: &str,
    inline: Option<&str>,
    words: &mut Words<'_>,
) -> Result<bool, String> {
    match flag {
        "-I" | "--invocation" => {
            let which = match (flag, inline) {
                ("-I", _) => String::from("0"),
                (_, Some(which)) => String::from(which),
                _ => value(flag, None, words, "an invocation")?,
            };
            let unit = options
                .last_unit
                .clone()
                .ok_or_else(|| alloc::format!("{flag} needs -u UNIT before it"))?;
            options.invocation = Some((unit, which));
        }
        "--case-sensitive" => {
            options.case_sensitive = Some(match inline {
                None | Some("yes" | "true" | "1" | "on") => true,
                Some("no" | "false" | "0" | "off") => false,
                Some(other) => return Err(alloc::format!("--case-sensitive={other}: yes or no")),
            });
        }
        "--user-unit" => {
            let unit = value(flag, inline, words, "a unit")?;
            add(&mut options.expr, user_unit_expr(&unit));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The options that shape the output. Answers whether `flag` was one.
fn presentation(
    options: &mut Options,
    flag: &str,
    inline: Option<&str>,
    words: &mut Words<'_>,
) -> Result<bool, String> {
    match flag {
        "-n" | "--lines" => {
            let count = value(flag, inline, words, "a number")?;
            let count = count
                .trim_start_matches('+')
                .parse()
                .map_err(|_| alloc::format!("{count}: not a number"))?;
            options.lines = Some(count);
        }
        "-e" | "--pager-end" => {
            let _ = options.lines.get_or_insert(1000);
        }
        "-r" | "--reverse" => options.reverse = true,
        "-f" | "--follow" => options.follow = true,
        "-o" | "--output" => {
            let name = value(flag, inline, words, "a format")?;
            options.output =
                Some(Output::named(&name).ok_or_else(|| alloc::format!("{name}: no such format"))?);
        }
        "--show-cursor" => options.show_cursor = true,
        "-F" | "--field" => options.field = Some(value(flag, inline, words, "a field")?),
        "-N" | "--fields" => options.fields = true,
        "--disk-usage" => options.disk_usage = true,
        "--vacuum-size" => {
            let text = value(flag, inline, words, "a size")?;
            options.vacuum.size =
                Some(size_bytes(&text).ok_or_else(|| alloc::format!("{text}: not a size"))?);
        }
        "--vacuum-time" => {
            let text = value(flag, inline, words, "a time")?;
            options.vacuum.time =
                Some(span_seconds(&text).ok_or_else(|| alloc::format!("{text}: not a time span"))?);
        }
        "--vacuum-files" => {
            let text = value(flag, inline, words, "a number")?;
            options.vacuum.files = Some(
                text.parse()
                    .map_err(|_| alloc::format!("{text}: not a number"))?,
            );
        }
        "--flush" => options.ask = Some(crate::control::Request::Flush),
        "--sync" => options.ask = Some(crate::control::Request::Sync),
        "--rotate" => options.ask = Some(crate::control::Request::Rotate),
        // test-watchdog's lode case: a debug build's service stops its loop.
        "--wedge-service" => options.ask = Some(crate::control::Request::Wedge),
        "--utc" => options.utc = true,
        "--no-pager" | "-a" | "--all" | "-q" | "--quiet" | "-l" | "--full" | "--no-hostname"
        | "-m" | "--merge" => {}
        _ => return Ok(false),
    }
    Ok(true)
}

/// Whether the word after `-b` is its value: a number or a boot id.
fn is_boot_word(word: &str) -> bool {
    let digits = word.trim_start_matches(['-', '+']);
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        || segment::parse_id(word).is_some()
}

/// `expr` and `more`.
fn add(expr: &mut Option<Expr>, more: Expr) {
    *expr = Some(match expr.take() {
        Some(existing) => existing.and(more),
        None => more,
    });
}

/// `UNIT@WHICH` as the unit and the run: `last`, an offset (`-1`, `0`,
/// `2`) or an invocation id. Any other `@` is the unit's own
/// (`getty@tty1.service`).
fn split_invocation(given: &str) -> (&str, Option<&str>) {
    match given.rsplit_once('@') {
        Some((unit, which)) if !unit.is_empty() && is_invocation_word(which) => (unit, Some(which)),
        _ => (given, None),
    }
}

/// Whether `word` names a run: `last`, an offset, or an id.
fn is_invocation_word(word: &str) -> bool {
    let digits = word.trim_start_matches(['-', '+']);
    word == "last"
        || (!digits.is_empty()
            && digits.len() < 10
            && digits.bytes().all(|byte| byte.is_ascii_digit()))
        || (word.len() == 32 && segment::parse_id(word).is_some())
}

/// The invocation id `which` names among `unit`'s runs, from the records
/// of `segments`: `last` or `0` the newest, `-N` the Nth before it, `N` the
/// Nth from the oldest kept, or an id given whole.
fn resolve_invocation(segments: &[Known], unit: &str, which: &str) -> Result<String, String> {
    if which.len() == 32 && segment::parse_id(which).is_some() {
        return Ok(which.to_ascii_lowercase());
    }
    let offset: i64 = if which == "last" {
        0
    } else {
        which
            .parse()
            .map_err(|_| alloc::format!("{which}: not a run of a unit"))?
    };
    let expr = unit_expr(unit);
    let options = Options {
        expr: Some(expr.clone()),
        ..Options::default()
    };
    let chosen = candidates(segments, None, &options, (None, None));
    // Each run's id once, in the order of its first record.
    let mut runs: Vec<(u64, Vec<u8>)> = Vec::new();
    for each in chosen {
        for record in records_of(each) {
            if !expr.matches(&record) {
                continue;
            }
            let Some(id) = record.get("_SYSTEMD_INVOCATION_ID") else {
                continue;
            };
            match runs.iter_mut().find(|(_, seen)| seen.as_slice() == id) {
                Some((first, _)) => *first = (*first).min(record.seqnum),
                None => runs.push((record.seqnum, Vec::from(id))),
            }
        }
    }
    runs.sort_by_key(|(first, _)| *first);
    let count = i64::try_from(runs.len()).unwrap_or(0);
    let index = if offset > 0 {
        offset - 1
    } else {
        count - 1 + offset
    };
    usize::try_from(index)
        .ok()
        .and_then(|index| runs.get(index))
        .map(|(_, id)| String::from_utf8_lossy(id).into_owned())
        .ok_or_else(|| {
            alloc::format!("{unit}: no run {which} in the log ({count} with an invocation id kept)")
        })
}

/// The options with a `-u UNIT@WHICH` run turned into its invocation id,
/// when one was asked for.
fn narrowed(options: &Options, segments: &[Known]) -> Result<Option<Options>, String> {
    let Some((unit, which)) = &options.invocation else {
        return Ok(None);
    };
    let id = resolve_invocation(segments, unit, which)?;
    let mut resolved = options.clone_selection();
    add(
        &mut resolved.expr,
        Expr::Test(Test::field("invocation", Op::Eq, id.as_bytes())),
    );
    Ok(Some(resolved))
}

/// `--user-unit UNIT`: a user manager's unit, as journalctl matches it.
fn user_unit_expr(unit: &str) -> Expr {
    let name = if unit.contains('.') || unit.contains('*') {
        String::from(unit)
    } else {
        alloc::format!("{unit}.service")
    };
    [
        "_SYSTEMD_USER_UNIT",
        "USER_UNIT",
        "COREDUMP_USER_UNIT",
        "OBJECT_SYSTEMD_USER_UNIT",
    ]
    .iter()
    .map(|field| Expr::Test(Test::field(field, Op::Eq, name.as_bytes())))
    .reduce(Expr::or)
    .unwrap_or_else(|| Expr::Test(Test::field("_SYSTEMD_USER_UNIT", Op::Eq, name.as_bytes())))
}

/// `-u UNIT`: the unit, and `UNIT.service` for a name with no type.
fn unit_expr(unit: &str) -> Expr {
    let exact = Expr::Test(Test::field("unit", Op::Eq, unit.as_bytes()));
    if unit.contains('.') || unit.contains('*') {
        return exact;
    }
    let service = alloc::format!("{unit}.service");
    exact.or(Expr::Test(Test::field("unit", Op::Eq, service.as_bytes())))
}

/// `30s`, `2min`, `1h`, `500ms`, a bare number of seconds: microseconds.
fn duration(text: &str) -> Option<u64> {
    if let Some(millis) = text.strip_suffix("ms") {
        return millis.parse::<u64>().ok()?.checked_mul(1000);
    }
    let micros = time::parse(&alloc::format!("+{text}"), 0, &Zone::utc())?;
    Some(micros)
}

/// Where a read finds its segments: store directories it opens itself, or
/// for a user who cannot, the user's own, which lode hands over
/// (`ferrix_lode_core::access`).
pub(crate) struct Source {
    /// The directories.
    pub(crate) dirs: Vec<Dir>,
    /// Their paths, in the same order.
    pub(crate) paths: Vec<Vec<u8>>,
    /// Whether to ask lode instead.
    pub(crate) passed: bool,
}

/// The store directories a read looks in.
pub(crate) fn directories(options: &Options) -> Result<Source, String> {
    let paths: Vec<&[u8]> = match &options.directory {
        Some(path) => alloc::vec![path.as_slice()],
        None => alloc::vec![store::PERSISTENT, store::VOLATILE],
    };
    let mut dirs = Vec::new();
    let mut opened = Vec::new();
    let mut refused = None;
    for path in paths {
        match Dir::open(path) {
            Ok(dir) => {
                dirs.push(dir);
                opened.push(Vec::from(path));
            }
            Err(error) if error.0 == sys::EACCES => refused = Some(path),
            Err(_) => {}
        }
    }
    if dirs.is_empty() {
        return match refused {
            // Not root, not adm: the user's own records, through lode.
            Some(_) if options.directory.is_none() => Ok(Source {
                dirs,
                paths: opened,
                passed: true,
            }),
            Some(path) => Err(alloc::format!(
                "{}: permission denied (root and members of adm read the log)",
                String::from_utf8_lossy(path)
            )),
            None => Err(String::from(
                "no log here: neither /var/log/journal nor /run/log/journal",
            )),
        };
    }
    Ok(Source {
        dirs,
        paths: opened,
        passed: false,
    })
}

/// A segment with its header, and its summary when it has one.
pub(crate) struct Known {
    /// The segment.
    pub(crate) segment: Segment,
    /// Its header.
    pub(crate) header: Header,
    /// Its summary: a sealed segment's (step 5).
    pub(crate) summary: Option<Summary>,
}

impl Known {
    /// The last sequence number it can hold: its summary's, or, being
    /// written, any.
    pub(crate) fn last_seq(&self) -> u64 {
        self.summary
            .as_ref()
            .map_or(u64::MAX, |summary| summary.seqs.1)
    }
}

/// Every segment with a readable header, oldest first.
pub(crate) fn known(source: &Source) -> Vec<Known> {
    let segments = if source.passed {
        match store::passed_segments() {
            Ok(segments) => segments,
            Err(why) => {
                complain(&alloc::format!("lode: {why}"));
                Vec::new()
            }
        }
    } else {
        store::all_segments(&source.dirs)
    };
    segments
        .into_iter()
        .filter_map(|segment| {
            let header = store::header(&segment)?;
            let summary = store::summary(&segment);
            Some(Known {
                segment,
                header,
                summary,
            })
        })
        .collect()
}

/// Close the files lode handed over for `segments`, if it did.
pub(crate) fn release(segments: &[Known]) {
    for each in segments {
        if let Some((fd, summary)) = each.segment.passed {
            sys::close(fd);
            if let Some(summary) = summary {
                sys::close(summary);
            }
        }
    }
}

/// The segments a read may find a match in: `boot`'s, and of those the
/// ones whose summary does not rule the options out (step 5).
pub(crate) fn candidates<'a>(
    segments: &'a [Known],
    boot: Option<[u8; 16]>,
    options: &Options,
    (since, until): (Option<u64>, Option<u64>),
) -> Vec<&'a Known> {
    segments
        .iter()
        .filter(|each| boot.is_none_or(|boot| boot == each.header.boot_id))
        .filter(|each| {
            each.summary.as_ref().is_none_or(|summary| {
                summary.overlaps(since, until)
                    && options.after.is_none_or(|after| summary.seqs.1 > after)
                    && options
                        .expr
                        .as_ref()
                        .is_none_or(|expr| summary.may_match(expr))
            })
        })
        .collect()
}

/// The records of one segment.
pub(crate) fn records_of(each: &Known) -> Vec<Record> {
    store::bytes(&each.segment, 0)
        .and_then(|bytes| segment::scan(&bytes, 0))
        .map(|scanned| {
            scanned
                .records
                .into_iter()
                .map(|found| found.record)
                .collect()
        })
        .unwrap_or_default()
}

/// The newest `count` records `options` lets through, reading the
/// candidate segments newest first and stopping once no segment left can
/// hold a newer match than the `count`th found (step 5: a unit's last
/// lines cost the same on a store of any size).
fn newest(
    candidates: &[&Known],
    options: &Options,
    window: (Option<u64>, Option<u64>),
    count: usize,
) -> Vec<Record> {
    let mut order: Vec<&&Known> = candidates.iter().collect();
    order.sort_by_key(|each| core::cmp::Reverse(each.last_seq()));
    let mut found: Vec<Record> = Vec::new();
    for each in order {
        if found.len() >= count
            && let Some(threshold) = found.get(count - 1).map(|record| record.seqnum)
            && each.last_seq() < threshold
        {
            break;
        }
        found.extend(
            records_of(each)
                .into_iter()
                .filter(|record| passes(options, record, window.0, window.1)),
        );
        found.sort_by_key(|record| core::cmp::Reverse(record.seqnum));
        found.truncate(count);
    }
    found.reverse();
    found
}

/// The boots, oldest first: each boot's id once, in the order of its first
/// segment.
pub(crate) fn boots(segments: &[Known]) -> Vec<[u8; 16]> {
    let mut order: Vec<[u8; 16]> = Vec::new();
    for each in segments {
        if !order.contains(&each.header.boot_id) {
            order.push(each.header.boot_id);
        }
    }
    order
}

/// The boot `-b` names.
pub(crate) fn chosen_boot(word: &str, boots: &[[u8; 16]]) -> Result<[u8; 16], String> {
    if let Some(id) = segment::parse_id(word) {
        return Ok(id);
    }
    let offset: i64 = if word.is_empty() {
        0
    } else {
        word.parse()
            .map_err(|_| alloc::format!("{word}: not a boot"))?
    };
    let count = i64::try_from(boots.len()).unwrap_or(0);
    let index = if offset > 0 {
        offset - 1
    } else {
        count - 1 + offset
    };
    usize::try_from(index)
        .ok()
        .and_then(|index| boots.get(index))
        .copied()
        .ok_or_else(|| alloc::format!("no boot {word} in the log ({count} kept)"))
}

/// Every record of `segments` that `boot` (if any) allows.
pub(crate) fn load(segments: &[Known], boot: Option<[u8; 16]>) -> Vec<Record> {
    let mut records = Vec::new();
    for each in segments {
        if boot.is_some_and(|boot| boot != each.header.boot_id) {
            continue;
        }
        if let Some(bytes) = store::bytes(&each.segment, 0)
            && let Some(scanned) = segment::scan(&bytes, 0)
        {
            records.extend(scanned.records.into_iter().map(|found| found.record));
        }
    }
    records.sort_by_key(|record| record.seqnum);
    records
}

/// What `-g` matches: a lower-case pattern in any case.
fn grep_matches(pattern: &[u8], message: &[u8]) -> bool {
    if pattern.iter().any(u8::is_ascii_uppercase) {
        return filter::contains(pattern, message);
    }
    filter::contains(pattern, &message.to_ascii_lowercase())
}

/// Whether `record` passes every option but the marks, `--around` and `-n`.
pub(crate) fn passes(
    options: &Options,
    record: &Record,
    since: Option<u64>,
    until: Option<u64>,
) -> bool {
    if options.after.is_some_and(|after| record.seqnum <= after)
        || since.is_some_and(|since| record.realtime_us < since)
        || until.is_some_and(|until| record.realtime_us > until)
    {
        return false;
    }
    if let Some(expr) = &options.expr
        && !expr.matches(record)
    {
        return false;
    }
    if let Some(pattern) = &options.grep
        && !pattern.is_match(record.message())
    {
        return false;
    }
    options.matches.is_empty()
        || options
            .matches
            .iter()
            .any(|group| field_group(group, record))
}

/// journalctl's matches: the same field or'd, different fields and'd.
fn field_group(group: &[(String, Vec<u8>)], record: &Record) -> bool {
    let mut names: Vec<&str> = group.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names.iter().all(|name| {
        group
            .iter()
            .filter(|(each, _)| each == name)
            .any(|(_, value)| match *name {
                // Not stored as fields: the level is the record's own.
                "PRIORITY" | "FERRIX_LEVEL" => {
                    let known = record.priority != UNSPECIFIED || *name == "FERRIX_LEVEL";
                    known && record.level_text().as_bytes() == value.as_slice()
                }
                _ => record.get(name) == Some(value.as_slice()),
            })
    })
}

/// The times `--since` and `--until` say.
pub(crate) fn window(options: &Options, zone: &Zone) -> Result<(Option<u64>, Option<u64>), String> {
    let now = sys::clock_us(sys::CLOCK_REALTIME);
    let parse = |text: &Option<String>| -> Result<Option<u64>, String> {
        text.as_ref()
            .map(|text| {
                time::parse(text, now, zone).ok_or_else(|| alloc::format!("{text}: not a time"))
            })
            .transpose()
    };
    Ok((parse(&options.since)?, parse(&options.until)?))
}

/// Cut `records` to the marks' window and `--around`'s.
fn narrow(options: &Options, all: &[Record], records: &mut Vec<Record>) {
    let mark_at = |text: &[u8], after: u64| {
        all.iter()
            .filter(|record| record.seqnum >= after)
            .filter(|record| {
                record
                    .get("MARK")
                    .is_some_and(|mark| filter::glob(text, mark))
            })
            .map(|record| record.seqnum)
            .collect::<Vec<u64>>()
    };
    let mut low = 0;
    if let Some(text) = &options.since_mark {
        low = mark_at(text, 0).last().copied().unwrap_or(u64::MAX);
    }
    let high = options
        .until_mark
        .as_ref()
        .and_then(|text| mark_at(text, low).first().copied())
        .unwrap_or(u64::MAX);
    records.retain(|record| record.seqnum >= low && record.seqnum <= high);
    if let Some((pattern, span)) = &options.around {
        let centres: Vec<u64> = all
            .iter()
            .filter(|record| grep_matches(pattern, record.message()))
            .map(|record| record.realtime_us)
            .collect();
        records.retain(|record| {
            centres
                .iter()
                .any(|&centre| record.realtime_us.abs_diff(centre) <= *span)
        });
    }
}

/// `lode [options]`: print the records asked for, then follow if asked.
fn show(options: &Options) -> i32 {
    let zone = if options.utc {
        Zone::utc()
    } else {
        zone::reader()
    };
    let (since, until) = match window(options, &zone) {
        Ok(window) => window,
        Err(why) => return usage(&why),
    };
    let source = match directories(options) {
        Ok(source) => source,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            return 1;
        }
    };
    let segments = known(&source);
    let resolved = match narrowed(options, &segments) {
        Ok(resolved) => resolved,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            return 1;
        }
    };
    let options = resolved.as_ref().unwrap_or(options);
    let boot = match &options.boot {
        Some(word) => match chosen_boot(word, &boots(&segments)) {
            Ok(boot) => Some(boot),
            Err(why) => {
                complain(&alloc::format!("lode: {why}"));
                return 1;
            }
        },
        None => None,
    };
    let wanted = options.lines.or(options.follow.then_some(10));
    let whole =
        options.since_mark.is_some() || options.until_mark.is_some() || options.around.is_some();
    let (mut records, last) = match wanted {
        Some(count) if !whole => {
            let chosen = candidates(&segments, boot, options, (since, until));
            let records = newest(&chosen, options, (since, until), count);
            let last = segments
                .iter()
                .filter_map(|each| each.summary.as_ref().map(|summary| summary.seqs.1))
                .chain(records.last().map(|record| record.seqnum))
                .chain(
                    segments
                        .last()
                        .map(|each| records_of(each).last().map_or(0, |record| record.seqnum)),
                )
                .max()
                .unwrap_or(0);
            (records, last)
        }
        _ => {
            let all = load(&segments, boot);
            let mut records: Vec<Record> = all
                .iter()
                .filter(|record| passes(options, record, since, until))
                .cloned()
                .collect();
            narrow(options, &all, &mut records);
            if let Some(count) = wanted {
                let skip = records.len().saturating_sub(count);
                let _ = records.drain(..skip);
            }
            (records, all.last().map_or(0, |record| record.seqnum))
        }
    };
    if options.levels {
        out(&format::level_table(&records));
        return 0;
    }
    let mut last = last;
    if options.reverse {
        records.reverse();
    }
    let output = options.output.unwrap_or(Output::Human);
    let mut buffer = Vec::new();
    for record in &records {
        format::write(record, output, &zone, &mut buffer);
        flush_if_full(&mut buffer);
    }
    if options.show_cursor
        && let Some(record) = records.last()
    {
        buffer.extend_from_slice(alloc::format!("-- cursor: {}\n", cursor::of(record)).as_bytes());
    }
    out(&buffer);
    release(&segments);
    if options.follow {
        follow(options, &source, boot, &zone, output, &mut last);
    }
    0
}

/// Write `buffer` out once it holds 64 KiB.
fn flush_if_full(buffer: &mut Vec<u8>) {
    if buffer.len() >= 64 * 1024 {
        out(buffer);
        buffer.clear();
    }
}

/// `-f`: every quarter second, print what was stored after `last`, from
/// the newest two segments of each class, each read from where the last
/// look stopped.
fn follow(
    options: &Options,
    source: &Source,
    boot: Option<[u8; 16]>,
    zone: &Zone,
    output: Output,
    last: &mut u64,
) {
    let mut places: Vec<(String, usize)> = Vec::new();
    loop {
        let segments = known(source);
        let mut fresh: Vec<Record> = Vec::new();
        let mut seen: Vec<(&str, usize)> = Vec::new();
        for each in segments.iter().rev() {
            let class = segment::class_of_name(&each.segment.name).unwrap_or_default();
            let count = match seen.iter_mut().find(|(name, _)| *name == class) {
                Some((_, count)) => {
                    *count += 1;
                    *count
                }
                None => {
                    seen.push((class, 1));
                    1
                }
            };
            if count > 2 || boot.is_some_and(|boot| boot != each.header.boot_id) {
                continue;
            }
            let from = places
                .iter()
                .find(|(name, _)| *name == each.segment.name)
                .map_or_else(|| each.header.encode().len(), |(_, offset)| *offset);
            let Some(bytes) = store::bytes(&each.segment, from) else {
                continue;
            };
            let (records, used) = segment::entries(&bytes);
            let host: alloc::rc::Rc<str> = alloc::rc::Rc::from(each.header.host.as_str());
            fresh.extend(records.into_iter().map(|mut record| {
                record.boot_id = each.header.boot_id;
                record.host = alloc::rc::Rc::clone(&host);
                record
            }));
            places.retain(|(name, _)| *name != each.segment.name);
            places.push((each.segment.name.clone(), from + used));
        }
        fresh.sort_by_key(|record| record.seqnum);
        let mut buffer = Vec::new();
        for record in fresh {
            if record.seqnum <= *last {
                continue;
            }
            *last = record.seqnum;
            if passes(options, &record, None, None) {
                format::write(&record, output, zone, &mut buffer);
            }
        }
        out(&buffer);
        release(&segments);
        // A user's look asks lode for every file: less often.
        sys::sleep_ms(if source.passed { 1000 } else { 250 });
    }
}

/// `--list-boots`.
fn list_boots(options: &Options) -> i32 {
    let zone = if options.utc {
        Zone::utc()
    } else {
        zone::reader()
    };
    let source = match directories(options) {
        Ok(source) => source,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            return 1;
        }
    };
    let segments = known(&source);
    let order = boots(&segments);
    let count = i64::try_from(order.len()).unwrap_or(0);
    let mut buffer = Vec::from(
        &b"IDX BOOT ID                           FIRST ENTRY                    LAST ENTRY\n"[..],
    );
    for (index, boot) in order.iter().enumerate() {
        let mine: Vec<&Known> = segments
            .iter()
            .filter(|each| each.header.boot_id == *boot)
            .collect();
        let first = mine.first().map_or(0, |each| each.header.created_us);
        let last = mine
            .iter()
            .filter_map(|each| each.summary.as_ref().map(|summary| summary.times.1))
            .max()
            .filter(|_| mine.last().is_some_and(|each| each.summary.is_some()));
        let last = last
            .or_else(|| {
                mine.last()
                    .and_then(|each| store::bytes(&each.segment, 0))
                    .and_then(|bytes| segment::scan(&bytes, 0))
                    .and_then(|scanned| {
                        scanned.records.last().map(|found| found.record.realtime_us)
                    })
            })
            .unwrap_or(first);
        let mut id = String::new();
        segment::push_hex(&mut id, boot);
        let offset = i64::try_from(index).unwrap_or(0) + 1 - count;
        buffer.extend_from_slice(
            alloc::format!(
                "{offset:>3} {id} {} {}\n",
                stamp(first, &zone),
                stamp(last, &zone)
            )
            .as_bytes(),
        );
    }
    out(&buffer);
    0
}

/// A time as `2026-10-23 14:01:02 +02:00`.
fn stamp(realtime_us: u64, zone: &Zone) -> String {
    let when = Civil::at(realtime_us, zone.offset_at(realtime_us));
    alloc::format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}",
        when.year,
        when.month,
        when.day,
        when.hour,
        when.minute,
        when.second,
        when.offset()
    )
}

/// `lode mark TEXT...`: a mark in the kernel log, which the service stores
/// with `MARK=TEXT`.
fn mark(words: &[String]) -> i32 {
    if words.is_empty() {
        return usage("mark needs a text");
    }
    let mut line = Vec::from(&b"<13>"[..]);
    line.extend_from_slice(console::MARK_PREFIX);
    line.extend_from_slice(words.join(" ").as_bytes());
    let written = sys::open(b"/dev/kmsg", sys::O_WRONLY).and_then(|fd| {
        let result = sys::write(fd, &line);
        sys::close(fd);
        result
    });
    match written {
        Ok(_) => 0,
        Err(error) => {
            complain(&alloc::format!(
                "lode: writing the mark to /dev/kmsg: errno {}",
                error.0
            ));
            1
        }
    }
}

/// `lode verify`: every segment's good length, and with `--kernel` the
/// chosen boot's kernel sequence, with any gap no record says (status 1).
fn verify(options: &Options) -> i32 {
    let source = match directories(options) {
        Ok(source) => source,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            return 1;
        }
    };
    let segments = known(&source);
    let mut buffer = Vec::new();
    let mut status = 0;
    for each in &segments {
        let Some(bytes) = store::bytes(&each.segment, 0) else {
            continue;
        };
        let Some(scanned) = segment::scan(&bytes, 0) else {
            buffer
                .extend_from_slice(alloc::format!("{}: no header\n", each.segment.name).as_bytes());
            status = 1;
            continue;
        };
        let torn = bytes.len() - scanned.good;
        buffer.extend_from_slice(
            alloc::format!(
                "{}: {} record(s), {} byte(s){}\n",
                each.segment.name,
                scanned.records.len(),
                bytes.len(),
                if torn > 0 {
                    alloc::format!(", {torn} byte(s) past the last good record")
                } else {
                    String::new()
                }
            )
            .as_bytes(),
        );
    }
    // Every blob a record names is in the container (§21.4).
    if !source.passed {
        let stores: Vec<usize> = source.dirs.iter().map(|dir| dir.fd).collect();
        let (said, well) = crate::crashes::verify(&stores, &load(&segments, None));
        buffer.extend_from_slice(&said);
        if !well {
            status = 1;
        }
    }
    if options.kernel_gaps {
        let boot = chosen_boot(options.boot.as_deref().unwrap_or(""), &boots(&segments));
        let Ok(boot) = boot else {
            complain("lode: no boot to check");
            return 1;
        };
        let records = load(&segments, Some(boot));
        let refs: Vec<&Record> = records.iter().collect();
        let gaps = ingest::kernel_gaps(&refs);
        let restarts = records
            .iter()
            .filter(|record| record.get_str("MESSAGE_ID") == Some(ingest::MESSAGE_ID_RESTARTED))
            .count();
        buffer.extend_from_slice(
            alloc::format!(
                "kernel seq {}..{}: {} held, {} said lost, {} restart(s), unsaid gaps: {}\n",
                gaps.first.unwrap_or(0),
                gaps.last.unwrap_or(0),
                gaps.held,
                gaps.said_lost,
                restarts,
                if gaps.unsaid.is_empty() {
                    String::from("none")
                } else {
                    alloc::format!("{:?}", gaps.unsaid)
                }
            )
            .as_bytes(),
        );
        if !gaps.unsaid.is_empty() {
            status = 1;
        }
    }
    out(&buffer);
    status
}

/// Ask the service to seal every segment: on its control socket, or with
/// an older lode through the kernel log it reads.
fn ask_rotation() -> Result<(), String> {
    if crate::admin::ask_lode(crate::control::Request::Rotate).is_ok() {
        return Ok(());
    }
    let mut line = Vec::from(&b"<13>"[..]);
    line.extend_from_slice(crate::serve::ROTATE);
    line.extend_from_slice(b": requested");
    let fd = sys::open(b"/dev/kmsg", sys::O_WRONLY)
        .map_err(|error| alloc::format!("opening /dev/kmsg: errno {}", error.0))?;
    let written = sys::write(fd, &line);
    sys::close(fd);
    let _ = written.map_err(|error| alloc::format!("writing to /dev/kmsg: errno {}", error.0))?;
    // The service reads the request within a wakeup: a quarter second.
    sys::sleep_ms(600);
    Ok(())
}

/// `lode rotate`.
fn rotate() -> i32 {
    match ask_rotation() {
        Ok(()) => 0,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            1
        }
    }
}

/// `lode delete`: rotate, then rewrite every sealed segment holding a
/// record that matches, without it, and say in the log what was removed.
/// The newest segment of each class is left, since the service may be
/// writing it; the count of what it held that matched is said.
fn delete(options: &Options) -> i32 {
    if options.expr.is_none() && options.matches.is_empty() && options.grep.is_none() {
        return usage("delete needs --where, a match or -g: it never removes everything");
    }
    if sys::getuid() != 0 {
        complain("lode: delete is root's");
        return 1;
    }
    if let Err(why) = ask_rotation() {
        complain(&alloc::format!("lode: {why}"));
        return 1;
    }
    let zone = zone::reader();
    let (since, until) = match window(options, &zone) {
        Ok(window) => window,
        Err(why) => return usage(&why),
    };
    let source = match directories(options) {
        Ok(source) => source,
        Err(why) => {
            complain(&alloc::format!("lode: {why}"));
            return 1;
        }
    };
    let segments = known(&source);
    let boot = options
        .boot
        .as_ref()
        .and_then(|word| chosen_boot(word, &boots(&segments)).ok());
    let mut newest: Vec<&str> = Vec::new();
    let mut removed = 0;
    let mut rewritten = 0;
    let mut left = 0;
    for each in segments.iter().rev() {
        let class = segment::class_of_name(&each.segment.name).unwrap_or_default();
        let open = !newest.contains(&class);
        if open {
            newest.push(class);
        }
        if boot.is_some_and(|boot| boot != each.header.boot_id) {
            continue;
        }
        let Some(bytes) = store::bytes(&each.segment, 0) else {
            continue;
        };
        let matching = |record: &Record| passes(options, record, since, until);
        let Some((rest, count)) = segment::rewrite(&bytes, matching) else {
            continue;
        };
        if count == 0 {
            continue;
        }
        if open {
            left += count;
            continue;
        }
        // A compressed segment stays compressed.
        let rest = if store::segment_compressed(&each.segment) {
            ferrix_lode_core::compress::compress(rest.clone()).unwrap_or(rest)
        } else {
            rest
        };
        match replace(&each.segment, &rest) {
            Ok(()) => {
                store::write_summary(each.segment.dir, &each.segment.name);
                removed += count;
                rewritten += 1;
            }
            Err(why) => {
                complain(&alloc::format!("lode: {}: {why}", each.segment.name));
                return 1;
            }
        }
    }
    let text = alloc::format!(
        "removed {removed} record(s) from {rewritten} segment(s) by uid {}; {left} in segments still being written left",
        sys::getuid()
    );
    let mut line = Vec::from(&b"<13>lode-delete: "[..]);
    line.extend_from_slice(text.as_bytes());
    if let Ok(fd) = sys::open(b"/dev/kmsg", sys::O_WRONLY) {
        let _ = sys::write(fd, &line);
        sys::close(fd);
    }
    out(alloc::format!("lode: {text}\n").as_bytes());
    0
}

/// Put `bytes` in place of `segment`: a new file beside it, synced, then
/// renamed over it, so a crash leaves the old one or the new one whole.
fn replace(segment: &Segment, bytes: &[u8]) -> Result<(), String> {
    let temporary = ferrix_lode_core::access::temporary(&segment.name, ".new");
    let _ = sys::unlinkat(segment.dir, temporary.as_bytes());
    let fd = sys::openat(
        segment.dir,
        temporary.as_bytes(),
        sys::O_WRONLY | sys::O_CREAT | sys::O_EXCL | sys::O_CLOEXEC,
        0o640,
    )
    .map_err(|error| alloc::format!("making its replacement: errno {}", error.0))?;
    let _ = sys::fchown(fd, crate::serve::UID, crate::serve::GID);
    let written = sys::write_all(fd, bytes).and_then(|()| sys::fdatasync(fd));
    sys::close(fd);
    written.map_err(|error| alloc::format!("writing its replacement: errno {}", error.0))?;
    sys::renameat(segment.dir, temporary.as_bytes(), segment.name.as_bytes())
        .map_err(|error| alloc::format!("putting its replacement in place: errno {}", error.0))
}

/// `lode session begin|end ...`: what a seat's owner other than `sessiond`
/// (a kiosk's starter, a test) tells lode, on its root-only socket.
fn announce(words: &[String]) -> i32 {
    let line = match words.split_first() {
        Some((verb, rest)) if verb == "begin" && !rest.is_empty() => {
            alloc::format!("SESSION {}\n", rest.join(" "))
        }
        Some((verb, [id])) if verb == "end" => alloc::format!("END {id}\n"),
        _ => {
            return usage(
                "session begin ID seat=S uid=U pid=P scope=SCOPE unit=UNIT token=HEX, or session end ID",
            );
        }
    };
    if ferrix_lode_core::session::parse(line.trim_end()).is_none() {
        return usage("that is not a session line lode takes");
    }
    let sent = connect(crate::seat::SOCKET).and_then(|fd| {
        let result = sys::write_all(fd, line.as_bytes());
        sys::close(fd);
        result
    });
    match sent {
        Ok(_) => 0,
        Err(error) => {
            complain(&alloc::format!(
                "lode: telling lode on {}: errno {} (root's, and lode must be running)",
                String::from_utf8_lossy(crate::seat::SOCKET),
                error.0
            ));
            1
        }
    }
}

/// `lode events`: each kind of event, on or off, its level and where that
/// was set -- the defaults, `/etc/ferrix/lode.d/events.conf`, then the
/// reader's own `~/.config/ferrix/lode/events.conf`, which overrides the
/// kinds made in their session.
fn events() -> i32 {
    let mut events = ferrix_lode_core::events::Events::default();
    let system = "/etc/ferrix/lode.d/events.conf";
    let mut files = alloc::vec![String::from(system)];
    if let Some(home) = environment("HOME") {
        files.push(alloc::format!("{home}/.config/ferrix/lode/events.conf"));
    }
    for path in files {
        let Some(bytes) = sys::read_small(path.as_bytes()) else {
            continue;
        };
        if let Err(error) = events.apply(&String::from_utf8_lossy(&bytes), &path) {
            complain(&alloc::format!(
                "lode: {path}:{}: {}",
                error.line,
                error.why
            ));
        }
    }
    out(events.table().as_bytes());
    0
}

/// A variable of this process's environment.
fn environment(name: &str) -> Option<String> {
    let environ = sys::read_small(b"/proc/self/environ")?;
    environ.split(|&byte| byte == 0).find_map(|entry| {
        let value = entry.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
        Some(String::from_utf8_lossy(value).into_owned())
    })
}

/// Connect to a stream socket at `path`, blocking: the descriptor.
pub(crate) fn connect(path: &[u8]) -> Result<usize, sys::Errno> {
    connect_kind(path, ferrix_rt::linux::SOCK_STREAM)
}

/// Connect to a socket of `kind` at `path`, blocking: the descriptor.
pub(crate) fn connect_kind(path: &[u8], kind: usize) -> Result<usize, sys::Errno> {
    use ferrix_rt::linux as rt;
    let fd = rt::socket(rt::AF_UNIX, kind | sys::O_CLOEXEC, 0)?;
    let Some((address, length)) = rt::sockaddr_un(path) else {
        sys::close(fd);
        return Err(sys::Errno(22));
    };
    // SAFETY: `address` is a `sockaddr_un` of `length` bytes, read for the call.
    let connected = unsafe {
        rt::call(
            rt::numbers::CONNECT,
            [fd, address.as_ptr() as usize, length, 0, 0, 0],
        )
    };
    match connected {
        Ok(_) => Ok(fd),
        Err(error) => {
            sys::close(fd);
            Err(error)
        }
    }
}

/// Read frames from `fd` into `buf` until one is whole: it, or `None` at
/// the end or on a frame that does not read.
fn next_frame(fd: usize, buf: &mut Vec<u8>) -> Option<ferrix_lode_capture::Message> {
    use ferrix_lode_capture::Message;
    let mut chunk = [0_u8; 4096];
    loop {
        match Message::decode(buf) {
            Ok(Some((message, used))) => {
                let _ = buf.drain(..used);
                return Some(message);
            }
            Ok(None) => {}
            Err(_) => return None,
        }
        match sys::read(fd, &mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(got) => buf.extend_from_slice(chunk.get(..got).unwrap_or_default()),
        }
    }
}

/// `lode provide-stub TOKEN [SEAT]`: the provider protocol's smallest peer,
/// for a test or a provider's author: registers with `TOKEN`, says whether
/// lode accepted it, then answers every request with a 2x2 picture.
fn provide_stub(words: &[String]) -> i32 {
    use ferrix_lode_capture::{FORMAT_QOI, Message, qoi};
    let Some(token) = words.first().and_then(|word| segment::parse_id(word)) else {
        return usage("provide-stub needs the session's token, 32 hex digits");
    };
    let seat = words
        .get(1)
        .cloned()
        .unwrap_or_else(|| String::from("seat0"));
    let mut fd = None;
    for _ in 0..100 {
        if let Ok(connected) = connect(b"/run/lode/capture") {
            fd = Some(connected);
            break;
        }
        sys::sleep_ms(100);
    }
    let Some(fd) = fd else {
        complain("lode: provide-stub: /run/lode/capture never answered (is Capture=yes?)");
        return 1;
    };
    let register = Message::Register {
        name: String::from("provide-stub"),
        seat,
        outputs: String::from("stub-1"),
        formats: FORMAT_QOI,
        token,
    };
    if sys::write_all(fd, &register.encode()).is_err() {
        return 1;
    }
    let mut buf = Vec::new();
    match next_frame(fd, &mut buf) {
        Some(Message::Accepted { .. }) => out(b"provide-stub: accepted\n"),
        _ => {
            out(b"provide-stub: refused\n");
            return 1;
        }
    }
    // Two rows of two: red, green; blue, white (XRGB in memory: B, G, R, X).
    let screen = [0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
    let picture = qoi::encode(2, 2, 8, &screen).unwrap_or_default();
    while let Some(message) = next_frame(fd, &mut buf) {
        if let Message::Capture {
            request, seqnum, ..
        } = message
        {
            let image = Message::Image {
                request,
                format: FORMAT_QOI,
                width: 2,
                height: 2,
                bytes: picture.clone(),
            };
            if sys::write_all(fd, &image.encode()).is_err() {
                break;
            }
            out(alloc::format!("provide-stub: sent record {seqnum}'s picture\n").as_bytes());
        }
    }
    0
}

/// The connection `lode cat` sends on: a stream with its header, or a
/// datagram socket; `None` when lode is not there to take it.
pub(crate) fn open_cat(
    journal: bool,
    identifier: &str,
    priority: Option<u8>,
    echo: bool,
) -> Option<usize> {
    if journal {
        return connect_datagram(b"/run/systemd/journal/socket").ok();
    }
    let fd = connect(b"/run/systemd/journal/stdout").ok()?;
    // A stream's info is every unit's default and reads as no level, so
    // `-p info` is said on each line instead (`<6>`).
    // The seventh line, journald's "forward to console", says the lines
    // also go to standard output (`--echo`), whose copy lode keeps once.
    let header = alloc::format!(
        "{identifier}\n\n{}\n1\n0\n0\n{}\n",
        priority.unwrap_or(6),
        u8::from(echo)
    );
    if sys::write_all(fd, header.as_bytes()).is_err() {
        sys::close(fd);
        return None;
    }
    Some(fd)
}

/// A stdout stream to lode under `identifier`, its header said; `None`
/// when lode is not there.
pub(crate) fn open_stream(identifier: &str) -> Option<usize> {
    open_cat(false, identifier, None, false)
}

/// Whole `lines` to lode on `fd`; whether it took them.
pub(crate) fn send_lines(
    fd: usize,
    journal: bool,
    identifier: &str,
    priority: Option<u8>,
    lines: Vec<u8>,
) -> bool {
    if lines.is_empty() {
        return true;
    }
    if !journal {
        return sys::send_all(fd, &info_said(priority, lines)).is_ok();
    }
    for line in lines
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        send_native(fd, identifier, priority, line);
    }
    true
}

/// A stream's `chunk` of whole lines, each begun `<6>` when `-p info` was
/// asked for: a stream's own info is its default, and reads as no level.
pub(crate) fn info_said(priority: Option<u8>, chunk: Vec<u8>) -> Vec<u8> {
    if priority != Some(6) {
        return chunk;
    }
    let mut said = Vec::with_capacity(chunk.len() + 16);
    for line in chunk.split_inclusive(|&byte| byte == b'\n') {
        said.extend_from_slice(b"<6>");
        said.extend_from_slice(line);
    }
    said
}

/// One line as a native-protocol datagram on the connected `fd`.
fn send_native(fd: usize, identifier: &str, priority: Option<u8>, line: &[u8]) {
    let mut datagram = Vec::new();
    if let Some(priority) = priority {
        datagram.extend_from_slice(alloc::format!("PRIORITY={priority}\n").as_bytes());
    }
    datagram.extend_from_slice(alloc::format!("SYSLOG_IDENTIFIER={identifier}\n").as_bytes());
    if line.contains(&b'\n') {
        datagram.extend_from_slice(b"MESSAGE\n");
        datagram.extend_from_slice(&u64::try_from(line.len()).unwrap_or(0).to_le_bytes());
    } else {
        datagram.extend_from_slice(b"MESSAGE=");
    }
    datagram.extend_from_slice(line);
    datagram.push(b'\n');
    let _ = sys::write(fd, &datagram);
}

/// A datagram socket connected to `path`.
pub(crate) fn connect_datagram(path: &[u8]) -> Result<usize, sys::Errno> {
    use ferrix_rt::linux as rt;
    let fd = rt::socket(rt::AF_UNIX, 2, 0)?;
    let Some((address, length)) = rt::sockaddr_un(path) else {
        sys::close(fd);
        return Err(sys::Errno(22));
    };
    // SAFETY: `address` is a `sockaddr_un` of `length` bytes, read for the call.
    let connected = unsafe {
        rt::call(
            rt::numbers::CONNECT,
            [fd, address.as_ptr() as usize, length, 0, 0, 0],
        )
    };
    match connected {
        Ok(_) => Ok(fd),
        Err(error) => {
            sys::close(fd);
            Err(error)
        }
    }
}

/// `lode bench RECORDS [DIR]`: write a store of `RECORDS` records spread
/// over 200 units in 16 MiB segments, sealed and summarised, into `DIR`
/// (`/tmp/lode-bench`), then time `-u <a rare unit> -n 50` read through the
/// summaries and by reading every segment. Step 5's benchmark.
fn bench(words: &[String]) -> i32 {
    use ferrix_lode_core::record::Record;
    let Some(count) = words.first().and_then(|word| word.parse::<u64>().ok()) else {
        return usage("bench needs a number of records");
    };
    let path = words
        .get(1)
        .map_or(b"/tmp/lode-bench".to_vec(), |dir| dir.clone().into_bytes());
    let _ = sys::mkdirat(sys::AT_FDCWD, &path, 0o755);
    let Ok(dir) = Dir::open(&path) else {
        complain("lode: bench: no directory");
        return 1;
    };
    let header = |first: u64| Header {
        boot_id: [0xbe; 16],
        machine_id: [0; 16],
        first_seqnum: first,
        created_us: 1_700_000_000_000_000,
        host: String::from("bench"),
    };
    let mut bytes = header(1).encode();
    let mut first = 1;
    let write = |first: u64, bytes: &[u8]| {
        let name = segment::file_name("system", &[0xbe; 16], first);
        if let Ok(fd) = sys::openat(
            dir.fd,
            name.as_bytes(),
            sys::O_WRONLY | sys::O_CREAT | sys::O_TRUNC | sys::O_CLOEXEC,
            0o644,
        ) {
            let _ = sys::write_all(fd, bytes);
            sys::close(fd);
            store::write_summary(dir.fd, &name);
        }
    };
    for seq in 1..=count {
        // Unit 0 is rare: only in the first and the last thousand records.
        let unit = if seq <= 1000 || seq + 1000 > count {
            0
        } else {
            1 + seq % 199
        };
        let mut record = Record::new(6, 1_700_000_000_000_000 + seq, seq);
        record.seqnum = seq;
        record.push(
            "MESSAGE",
            alloc::format!("bench record {seq}, a line of about the length a driver writes")
                .as_bytes(),
        );
        record.push("UNIT", alloc::format!("unit{unit}.service").as_bytes());
        record.push("SYSLOG_IDENTIFIER", alloc::format!("unit{unit}").as_bytes());
        segment::encode_record(&record, &mut bytes);
        if bytes.len() >= 16 * 1024 * 1024 {
            write(first, &bytes);
            first = seq + 1;
            bytes = header(first).encode();
        }
    }
    write(first, &bytes);
    let dirs = Source {
        dirs: alloc::vec![Dir { fd: dir.fd }],
        paths: alloc::vec![path],
        passed: false,
    };
    let options = Options {
        expr: Some(unit_expr("unit0.service")),
        ..Options::default()
    };
    let started = sys::clock_us(sys::CLOCK_MONOTONIC);
    let segments = known(&dirs);
    let chosen = candidates(&segments, None, &options, (None, None));
    let fast = newest(&chosen, &options, (None, None), 50);
    let summarised = sys::clock_us(sys::CLOCK_MONOTONIC) - started;
    let started = sys::clock_us(sys::CLOCK_MONOTONIC);
    let all = load(&segments, None);
    let slow: Vec<&Record> = all
        .iter()
        .filter(|record| passes(&options, record, None, None))
        .collect();
    let whole = sys::clock_us(sys::CLOCK_MONOTONIC) - started;
    let same = fast.len() == 50
        && slow.len() >= 50
        && slow
            .get(slow.len() - 50..)
            .is_some_and(|tail| tail.iter().zip(&fast).all(|(a, b)| a.seqnum == b.seqnum));
    out(alloc::format!(
        "bench: {count} records, {} segments; -u unit0 -n 50: {} ms through summaries, {} ms reading all; same answer: {}\n",
        segments.len(),
        summarised / 1000,
        whole / 1000,
        if same { "yes" } else { "no" }
    )
    .as_bytes());
    i32::from(!same)
}
