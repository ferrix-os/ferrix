//! The `--everything` desktop as a session of the user `ferrix`
//! (`docs/AUTH.md` §6, customer 2026-10-03).
//!
//! `init`'s `hyprix.service` starts `/bin/sessiond --user ferrix --headless
//! WxH --display-wait SECONDS -- /bin/hyprix ...` instead of the compositor
//! itself. `sessiond` is root and owns seat0's devices; the compositor, and every program it starts, run as
//! `ferrix` (`src/user/system/linux/compositor/sessiond`).
//!
//! What the desktop's configuration started as root and has to stay root
//! becomes a unit of `graphical.target` here instead of an `exec-once`:
//! `sshdt`, which listens on port 22 with a host key only root reads, and
//! `dhcpc`, which configures the interface and stays to renew its lease. `data-home.service` gives
//! `/data/home` and `/data/steam` to the user, as Steam's desktop script did
//! as root.
//!
//! A desktop that runs as root points its clients' `XDG_RUNTIME_DIR` at
//! `/tmp` (`crate::chrome::DESKTOP_ENV`), since root's session has no runtime
//! directory of its own. A session has one, `/run/user/<uid>`, where the
//! compositor puts its sockets: the line is taken out, or every client would
//! look for the compositor in `/tmp` and `hyprctl` and waybar's workspaces
//! would find nothing.
//!
//! The host's own `hyprland.conf`, which `--everything` reads, is copied to
//! `~/.config/hypr` with the rest, and `/etc/hyprland.conf` sources that copy
//! where the host's text was (`source = ~/.config/hypr/hyprland.conf`), with
//! xtask's own lines before and after it as they were: an edit made to it in
//! Ferrix is what the next start reads.
//!
//! The carried dotfiles go to `/etc/skel` instead of root's home, and
//! `sessiond` copies each into `/home/ferrix` the first time, so an edit made
//! in Ferrix is kept; `--reset-flash` starts the home over and the next boot
//! copies them again. A carried file under `home/`, which a host's
//! configuration names by its host path, goes to [`HOME_COPY`] instead,
//! since the home disk's mount hides the archive's `/home`; `sessiond` puts
//! it back in place at every boot.

use crate::ports::{Content, File};

/// The account the session runs as.
pub(crate) const USER: &str = "ferrix";

/// What `sessiond` seeds the account's home from, once a file.
pub(crate) const SKEL: &str = "etc/skel";

/// What `sessiond` copies into `/home` at every boot.
pub(crate) const HOME_COPY: &str = "usr/share/ferrix/home";

/// The programs a desktop's configuration starts that must stay root, by the
/// path its `exec-once` names: the unit each becomes, and its type.
const ROOT_PROGRAMS: [(&str, &str, &str, &str); 2] = [
    ("/bin/sshdt", "sshd", "simple", "The ssh server"),
    (
        "/bin/dhcpc",
        "net",
        "simple",
        "The interface's address, by DHCP",
    ),
];

/// What keeps the way in, as in `ssh.rs`'s unit: a program started over ssh runs in the
/// server's own group, and the default for a unit one of whose processes the OOM kill
/// ended is to stop the whole of it, for good. So one game killed on the N150 took its ssh
/// with it (2027-01-01), and only the plug brought it back.
const SSHD_STAYS: &str = "Restart=always\nRestartSec=1s\nKillMode=process\nOOMPolicy=continue\n";

/// Where the host's `hyprland.conf` is carried, among the dotfiles, and what
/// `/etc/hyprland.conf` sources in its place.
const USER_CONFIG: &str = ".config/hypr/hyprland.conf";

/// The script `data-home.service` runs.
const DATA_HOME: &str = "#!/bin/sh\n\
# Give the volume's home and Steam's tree to the session's user, once: what\n\
# Steam's desktop script did as root before the session ran as the user.\n\
for dir in /data/home /data/steam; do\n\
\t[ -d \"$dir\" ] || continue\n\
\t[ \"$(stat -c %u \"$dir\")\" = 1000 ] && continue\n\
\tchown -R 1000:1000 \"$dir\" && echo \"data-home: $dir is ferrix's\"\n\
done\n\
exit 0\n";

/// Where [`DATA_HOME`] goes.
const DATA_HOME_PATH: &str = "etc/ferrix/data-home.sh";

/// `config` and `ports` made into a session's: the root programs' lines
/// taken out and made units, the units for them and for `/data`'s home
/// added, the dotfiles moved to [`SKEL`] and [`HOME_COPY`], and `host`, the
/// host's `hyprland.conf` as `config` carries it, sourced from the user's
/// copy instead when that copy is carried.
pub(crate) fn for_session(config: &str, ports: &mut Vec<File>, host: Option<&str>) -> String {
    let host = host
        .map(str::trim_end)
        .filter(|text| !text.is_empty() && config.contains(text))
        .filter(|_| ports.iter().any(|file| file.path == USER_CONFIG));
    let config = match host {
        Some(text) => config.replacen(
            text,
            &format!(
                "# The user's own configuration, seeded once from the host's and kept \
                 (tools/common/xtask/src/session.rs).\nsource = ~/{USER_CONFIG}"
            ),
            1,
        ),
        None => config.to_owned(),
    };
    let mut kept = String::new();
    for line in config.lines() {
        let setting = line.trim().strip_prefix("env").map(str::trim_start);
        if setting.is_some_and(|rest| {
            rest.trim_start_matches('=')
                .trim_start()
                .starts_with("XDG_RUNTIME_DIR,")
        }) {
            kept.push_str(&format!(
                "# {line} -- the session's own, /run/user/<uid>, is kept\n"
            ));
            continue;
        }
        let command = line
            .trim()
            .strip_prefix("exec-once")
            .map(|rest| rest.trim_start().trim_start_matches('=').trim());
        let root = command.and_then(|command| {
            ROOT_PROGRAMS
                .iter()
                .find(|(path, ..)| command.split_whitespace().next() == Some(path))
                .map(|program| (command, program))
        });
        match root {
            Some((command, (_, name, kind, description))) => {
                kept.push_str(&format!(
                    "# {line} -- root's, so init's {name}.service runs it\n"
                ));
                ports.extend(unit(name, kind, description, command));
            }
            None => {
                kept.push_str(line);
                kept.push('\n');
            }
        }
    }
    ports.push(File {
        path: DATA_HOME_PATH.to_owned(),
        mode: 0o755,
        content: Content::Bytes(DATA_HOME.as_bytes().to_vec()),
    });
    ports.extend(unit(
        "data-home",
        "oneshot",
        "The data volume's home, the session user's",
        &format!("/bin/busybox sh /{DATA_HOME_PATH}"),
    ));
    for file in ports.iter_mut() {
        if file.path.starts_with(".config/") || file.path == ".config" {
            file.path = format!("{SKEL}/{}", file.path);
        } else if let Some(rest) = file.path.strip_prefix("home/") {
            file.path = format!("{HOME_COPY}/{rest}");
        }
    }
    kept
}

/// A unit of `graphical.target` running `command` as root, before the
/// compositor's, and the link that makes the target want it.
fn unit(name: &str, kind: &str, description: &str, command: &str) -> [File; 2] {
    let (limit, stays) = if name == "sshd" {
        ("StartLimitIntervalSec=0\n", SSHD_STAYS)
    } else {
        ("", "")
    };
    let text = format!(
        "# Root's part of the desktop, which its session runs as {USER} \
         (tools/common/xtask/src/session.rs).\n\
         [Unit]\n\
         Description={description}\n\
         Before=hyprix.service\n\
         {limit}\
         \n\
         [Service]\n\
         Type={kind}\n\
         ExecStart={command}\n\
         {stays}\
         StandardOutput=console\n\
         StandardError=console\n"
    );
    [
        File {
            path: format!("etc/ferrix/units/{name}.service"),
            mode: 0o644,
            content: Content::Bytes(text.into_bytes()),
        },
        File {
            path: format!("etc/ferrix/units/graphical.target.wants/{name}.service"),
            mode: 0o777,
            content: Content::Link(format!("/etc/ferrix/units/{name}.service")),
        },
    ]
}

/// The session's D-Bus session bus, which `sessiond` starts beside the
/// compositor (`docs/GNOME.md`, stage G1): the daemon, its configuration
/// and `NAME=VALUE` pairs for its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bus {
    pub(crate) daemon: String,
    pub(crate) config: String,
    pub(crate) env: Vec<(String, String)>,
}

impl Bus {
    /// `sessiond`'s words for it, before its `--`.
    pub(crate) fn words(&self) -> Vec<String> {
        let mut words = vec![
            "--session-bus".to_owned(),
            self.daemon.clone(),
            self.config.clone(),
        ];
        for (name, value) in &self.env {
            words.push("--session-env".to_owned());
            words.push(format!("{name}={value}"));
        }
        words
    }
}

/// Where [`SESSION_BUS_CONF`] goes: in the image, root's, not on the volume
/// the daemon comes from.
pub(crate) const SESSION_BUS_CONF_PATH: &str = "etc/ferrix/session-bus.conf";

/// The session bus's configuration (the certification consultant's G1
/// condition 5, ledger line 3123): Debian's `session.conf` less what G1
/// does not allow. One `<listen>`, `unix:runtime=yes`, the socket `bus` in
/// the account's `0700` runtime directory -- the address `sessiond` gives
/// the daemon too, which replaces it, and the daemon refuses a
/// configuration with none -- `EXTERNAL`
/// authentication alone, so no anonymous or cookie client and no TCP, the
/// services the volume ships as the only ones it starts, no eavesdropping,
/// and no `<include>` of any other file. Debian's limits are kept.
pub(crate) const SESSION_BUS_CONF: &str = r#"<!-- The session's bus on Ferrix (docs/GNOME.md, G1; tools/common/xtask/src/session.rs). -->
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:runtime=yes</listen>
  <auth>EXTERNAL</auth>
  <servicedir>/data/usr/share/dbus-1/services</servicedir>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
  <limit name="max_incoming_bytes">1000000000</limit>
  <limit name="max_incoming_unix_fds">250000000</limit>
  <limit name="max_outgoing_bytes">1000000000</limit>
  <limit name="max_outgoing_unix_fds">250000000</limit>
  <limit name="max_message_size">1000000000</limit>
  <limit name="service_start_timeout">120000</limit>
  <limit name="auth_timeout">240000</limit>
  <limit name="pending_fd_timeout">150000</limit>
  <limit name="max_completed_connections">100000</limit>
  <limit name="max_incomplete_connections">10000</limit>
  <limit name="max_connections_per_user">100000</limit>
  <limit name="max_pending_service_starts">10000</limit>
  <limit name="max_names_per_connection">50000</limit>
  <limit name="max_match_rules_per_connection">50000</limit>
  <limit name="max_replies_per_connection">50000</limit>
</busconfig>
"#;

/// The script `data-nosuid.service` runs: `/data` remounted `nosuid,nodev`,
/// and its line said; any other outcome fails the unit, and the compositor's
/// unit, which requires it, does not start (the certification consultant's
/// G1 condition 3, ledger line 3123).
const DATA_NOSUID: &str = r#"#!/bin/sh
# /data nosuid,nodev before anything runs from it (docs/GNOME.md, G1).
mount -o remount,nosuid,nodev /data || exit 1
line=$(grep ' /data ' /proc/mounts)
echo "data-nosuid: $line"
flags=",$(echo "$line" | cut -d' ' -f4),"
case $flags in
*,nosuid,*) ;;
*) echo 'data-nosuid: /data is not nosuid'; exit 1 ;;
esac
case $flags in
*,nodev,*) ;;
*) echo 'data-nosuid: /data is not nodev'; exit 1 ;;
esac
exit 0
"#;

/// Where [`DATA_NOSUID`] goes.
const DATA_NOSUID_PATH: &str = "etc/ferrix/data-nosuid.sh";

/// What `data-nosuid.service` prints before `/data`'s line.
pub(crate) const DATA_NOSUID_SAID: &str = "data-nosuid: ";

/// `data-nosuid.service`, its script and its link: a oneshot of
/// `graphical.target` before the compositor's unit, which requires it.
pub(crate) fn data_nosuid() -> Vec<File> {
    let mut files = vec![File {
        path: DATA_NOSUID_PATH.to_owned(),
        mode: 0o755,
        content: Content::Bytes(DATA_NOSUID.as_bytes().to_vec()),
    }];
    files.extend(unit(
        "data-nosuid",
        "oneshot",
        "The data volume, nosuid and nodev",
        &format!("/bin/busybox sh /{DATA_NOSUID_PATH}"),
    ));
    files
}

/// The waybar configuration's members that are lengths in pixels.
const BAR_LENGTHS: [&str; 4] = ["height", "width", "spacing", "icon-size"];

/// `--bar-zoom`: the carried waybar `by` times its size. Every `px` length in
/// its `style.css`, and the [`BAR_LENGTHS`] its configuration gives, are
/// multiplied; the host's own files are not touched, only what the image
/// seeds the home with. Ferrix's waybar draws at the output's scale 1, so a
/// desktop's bar on a phone is as many pixels as on a monitor a third as
/// dense: this is what makes it read there.
pub(crate) fn zoom_bar(ports: &mut [File], by: f64) {
    edit_bar(ports, |file, text| match file {
        BarFile::Style => zoom_style(text, by),
        BarFile::Config => zoom_config(text, by),
    });
}

/// `--bar-drop` and `--bar-margin-right`: the carried waybar without the
/// modules `drop` names, and `margin_right` pixels short of the screen's
/// right edge -- a desktop's bar on a phone, which has room for a few
/// modules and floats the app's buttons over the top right corner. Only
/// a module array written as plain strings is changed; one with a comment
/// inside is left as it is.
pub(crate) fn trim_bar(ports: &mut [File], drop: &[String], margin_right: Option<u32>) {
    edit_bar(ports, |file, text| match file {
        BarFile::Style => text.to_owned(),
        BarFile::Config => {
            let mut config = text.to_owned();
            for key in [
                "\"modules-left\"",
                "\"modules-center\"",
                "\"modules-right\"",
            ] {
                config = drop_modules(&config, key, drop);
            }
            match margin_right {
                Some(px) => config.replacen(
                    "\"modules-left\"",
                    &format!("\"margin-right\": {px},\n    \"modules-left\""),
                    1,
                ),
                None => config,
            }
        }
    });
}

/// `config`'s `key` array without the modules in `drop`.
fn drop_modules(config: &str, key: &str, drop: &[String]) -> String {
    let Some((before, after)) = config.split_once(key) else {
        return config.to_owned();
    };
    let Some((gap, rest)) = after.split_once('[') else {
        return config.to_owned();
    };
    let Some((items, tail)) = rest.split_once(']') else {
        return config.to_owned();
    };
    let names: Option<Vec<&str>> = items
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| item.strip_prefix('"')?.strip_suffix('"'))
        .collect();
    let Some(names) = names else {
        return config.to_owned();
    };
    let kept: Vec<String> = names
        .into_iter()
        .filter(|name| !drop.iter().any(|dropped| dropped == name))
        .map(|name| format!("\"{name}\""))
        .collect();
    format!("{before}{key}{gap}[{}]{tail}", kept.join(", "))
}

/// Which of waybar's files a carried file is.
enum BarFile {
    Style,
    Config,
}

/// Each carried waybar file made what `edit` makes of its text.
fn edit_bar(ports: &mut [File], edit: impl Fn(BarFile, &str) -> String) {
    for file in ports {
        let Content::Bytes(bytes) = &file.content else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let kind = if file.path.ends_with(".config/waybar/style.css") {
            BarFile::Style
        } else if [".config/waybar/config", ".config/waybar/config.jsonc"]
            .iter()
            .any(|name| file.path.ends_with(name))
        {
            BarFile::Config
        } else {
            continue;
        };
        file.content = Content::Bytes(edit(kind, text).into_bytes());
    }
}

/// `style` with every `<number>px` `by` times as long.
fn zoom_style(style: &str, by: f64) -> String {
    let mut out = String::with_capacity(style.len());
    let mut rest = style;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit() || c == '.') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let end = from
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(from.len());
        let (number, after) = from.split_at(end);
        // A digit inside a word -- `h1`, a colour's `#1e1e2e` -- is not a
        // length.
        let in_word = before
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '#');
        match number.parse::<f64>() {
            Ok(value) if !in_word && after.starts_with("px") => out.push_str(&length(value * by)),
            _ => out.push_str(number),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `config` with each [`BAR_LENGTHS`] member's number `by` times as large.
fn zoom_config(config: &str, by: f64) -> String {
    let mut out = config.to_owned();
    for name in BAR_LENGTHS {
        let key = format!("\"{name}\"");
        let mut zoomed = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some((before, after)) = rest.split_once(&key) {
            zoomed.push_str(before);
            zoomed.push_str(&key);
            rest = after;
            let Some(value) = after.trim_start().strip_prefix(':') else {
                continue;
            };
            let value = value.trim_start();
            let end = value
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(value.len());
            let (number, tail) = value.split_at(end);
            if let Ok(number) = number.parse::<f64>() {
                // What lay between the key and the number, kept as written.
                let gap = after.len() - value.len();
                zoomed.push_str(after.get(..gap).unwrap_or_default());
                zoomed.push_str(&length(number * by));
                rest = tail;
            }
        }
        zoomed.push_str(rest);
        out = zoomed;
    }
    out
}

/// A length as CSS and JSON write one: whole when it is.
fn length(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(file: &File) -> String {
        match &file.content {
            Content::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            _ => String::new(),
        }
    }

    #[test]
    fn the_hosts_config_is_sourced_from_the_users_copy() {
        let host = "$mainMod = SUPER\nbind = $mainMod, Q, exec, foot\n";
        let config = format!(
            "monitor = ,1920x1080,auto,1\n{}\nexec-once = /bin/vdagent\n",
            host.trim_end()
        );
        let mut ports = vec![File {
            path: USER_CONFIG.to_owned(),
            mode: 0o644,
            content: Content::Bytes(host.as_bytes().to_vec()),
        }];
        let kept = for_session(&config, &mut ports, Some(host));
        assert!(kept.contains("source = ~/.config/hypr/hyprland.conf\n"));
        assert!(!kept.contains("bind = $mainMod, Q"));
        assert!(kept.starts_with("monitor = ,1920x1080,auto,1\n"));
        assert!(kept.contains("exec-once = /bin/vdagent\n"));
        assert!(
            ports
                .iter()
                .any(|file| file.path == "etc/skel/.config/hypr/hyprland.conf")
        );
        // Not carried: the text stays as it was.
        let mut none = Vec::new();
        assert!(for_session(&config, &mut none, Some(host)).contains("bind = $mainMod, Q"));
    }

    #[test]
    fn root_programs_become_units_and_the_rest_stays() {
        let config = "env = XDG_RUNTIME_DIR,/tmp\n\
                      env = FONTCONFIG_FILE,/usr/share/ferrix/fonts/fonts.conf\n\
                      exec-once = /bin/term /bin/zinc\n\
                      exec-once = /bin/sshdt -b 0.0.0.0 -p 22\n\
                      exec-once = /bin/dhcpc -i eth0 -n\n\
                      exec-once = /bin/vdagent\n";
        let mut ports = vec![
            File {
                path: ".config/waybar/config.jsonc".to_owned(),
                mode: 0o644,
                content: Content::Bytes(b"{}".to_vec()),
            },
            File {
                path: "home/sebastian/.local/bin/hypr-launcher".to_owned(),
                mode: 0o755,
                content: Content::Bytes(b"#!/bin/sh\n".to_vec()),
            },
        ];
        let kept = for_session(config, &mut ports, None);
        assert!(kept.contains("exec-once = /bin/term /bin/zinc\n"));
        assert!(kept.contains("exec-once = /bin/vdagent\n"));
        assert!(
            !kept
                .lines()
                .any(|line| line.starts_with("env = XDG_RUNTIME_DIR"))
        );
        assert!(kept.contains("env = FONTCONFIG_FILE,"));
        assert!(
            !kept
                .lines()
                .any(|line| line.starts_with("exec-once = /bin/sshdt"))
        );
        assert!(
            !kept
                .lines()
                .any(|line| line.starts_with("exec-once = /bin/dhcpc"))
        );
        let sshd = ports
            .iter()
            .find(|file| file.path == "etc/ferrix/units/sshd.service")
            .expect("sshd.service");
        assert!(bytes(sshd).contains("ExecStart=/bin/sshdt -b 0.0.0.0 -p 22\n"));
        assert!(bytes(sshd).contains("StartLimitIntervalSec=0\n\n[Service]\n"));
        assert!(bytes(sshd).contains("Restart=always\n"));
        assert!(bytes(sshd).contains("OOMPolicy=continue\n"));
        let net = ports
            .iter()
            .find(|file| file.path == "etc/ferrix/units/net.service")
            .expect("net.service");
        assert!(bytes(net).contains("Type=simple\n"));
        assert!(!bytes(net).contains("Restart="));
        assert!(
            ports
                .iter()
                .any(|file| file.path == "etc/skel/.config/waybar/config.jsonc")
        );
        assert!(ports.iter().any(
            |file| file.path == "usr/share/ferrix/home/sebastian/.local/bin/hypr-launcher"
        ));
        assert!(
            ports.iter().any(
                |file| file.path == "etc/ferrix/units/graphical.target.wants/data-home.service"
            )
        );
    }
    #[test]
    fn the_bar_is_zoomed_in_the_image_and_nowhere_else() {
        let style = "* { font-size: 15px; min-height: 0; }\n\
                     #clock { margin: 4px -2px; padding: 0 2.5px; color: #1e1e2e; }\n\
                     h1 { border: 1px solid; }\n";
        let config = "{\n    // \"height\": 40 in a comment is zoomed too\n    \
                      \"height\": 40,\n    \"spacing\" : 6,\n    \"tray\": { \"icon-size\": 18 },\n    \
                      \"format\": \"{:%H:%M}\"\n}\n";
        let mut ports = vec![
            File {
                path: "etc/skel/.config/waybar/style.css".to_owned(),
                mode: 0o644,
                content: Content::Bytes(style.as_bytes().to_vec()),
            },
            File {
                path: "etc/skel/.config/waybar/config.jsonc".to_owned(),
                mode: 0o644,
                content: Content::Bytes(config.as_bytes().to_vec()),
            },
            File {
                path: "etc/skel/.config/foot/foot.ini".to_owned(),
                mode: 0o644,
                content: Content::Bytes(b"pad=4px\n".to_vec()),
            },
        ];
        zoom_bar(&mut ports, 3.0);
        assert_eq!(
            bytes(&ports[0]),
            "* { font-size: 45px; min-height: 0; }\n\
             #clock { margin: 12px -6px; padding: 0 7.5px; color: #1e1e2e; }\n\
             h1 { border: 3px solid; }\n"
        );
        let zoomed = bytes(&ports[1]);
        assert!(zoomed.contains("\"height\": 120,") && zoomed.contains("\"spacing\" : 18,"));
        assert!(zoomed.contains("\"icon-size\": 54 }") && zoomed.contains("{:%H:%M}"));
        assert_eq!(bytes(&ports[2]), "pad=4px\n");
    }
    #[test]
    fn a_phones_bar_keeps_what_fits_and_clears_the_apps_buttons() {
        let config = "{\n    \"height\": 40,\n    \"modules-left\":   [\"custom/launcher\", \"hyprland/window\"],\n    \
                      \"modules-center\": [\"custom/clock\"],\n    \
                      \"modules-right\":  [\"custom/ws-1\", \"custom/ws-2\",\n                       \
                      \"cpu\", \"tray\"],\n    \"cpu\": { \"format\": \"cpu {usage}%\" }\n}\n";
        let mut ports = vec![File {
            path: "etc/skel/.config/waybar/config.jsonc".to_owned(),
            mode: 0o644,
            content: Content::Bytes(config.as_bytes().to_vec()),
        }];
        let drop = ["hyprland/window", "cpu", "tray"].map(str::to_owned);
        trim_bar(&mut ports, &drop, Some(150));
        assert_eq!(
            bytes(&ports[0]),
            "{\n    \"height\": 40,\n    \"margin-right\": 150,\n    \
             \"modules-left\":   [\"custom/launcher\"],\n    \
             \"modules-center\": [\"custom/clock\"],\n    \
             \"modules-right\":  [\"custom/ws-1\", \"custom/ws-2\"],\n    \
             \"cpu\": { \"format\": \"cpu {usage}%\" }\n}\n"
        );
    }
}
