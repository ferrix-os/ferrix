//! The DHCP client, `/bin/dhcpc` (`src/user/system/linux/dhcp`): built for
//! an architecture and carried by every image that takes a lease -- the
//! desktop's, `test-net`'s, `devloop`'s and the scripts' that ask for one
//! before they fetch. It replaces busybox's `udhcpc` and the lease script
//! that ran `ip` and `sed` for it: the client applies the lease itself, over
//! rtnetlink.

use std::path::PathBuf;

use crate::paths::{self, Arch};
use crate::ports::{Content, File};
use crate::{Error, Result, zinc};

/// The workspace.
const DIR: &str = "src/user/system/linux/dhcp";

/// Where the program goes.
pub(crate) const PROGRAM: &str = "bin/dhcpc";

/// Build `dhcpc` for `arch`, or `None` where there is no musl target.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn build(arch: Arch) -> Result<Option<PathBuf>> {
    let Some(target) = zinc::target(arch) else {
        println!("  dhcpc is not built for {arch} yet");
        return Ok(None);
    };
    let target_dir = paths::target_dir().join("dhcp");
    let program = target_dir.join(target).join("release").join("dhcpc");
    crate::builds::Build::guest(
        arch,
        format!("cargo build (dhcpc) --target {target}"),
        paths::workspace_root().join(DIR),
    )
    .args(["build", "--release", "--target", target])
    .env("CARGO_TARGET_DIR", &target_dir)
    // As pkg's: RUSTFLAGS replaces the flags every config file up the tree
    // would merge, and rust-lld is the whole toolchain with the musl
    // targets' own C runtime.
    .env("RUSTFLAGS", zinc::RUSTFLAGS)
    .env(&crate::apps::linker_variable(target), "rust-lld")
    .output(&program)
    .run()?;
    Ok(Some(program))
}

/// What an image carries for DHCP on `arch`: `/bin/dhcpc`.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn carried(arch: Arch) -> Result<Vec<File>> {
    let Some(program) = build(arch)? else {
        return Ok(Vec::new());
    };
    let bytes = std::fs::read(&program)
        .map_err(|error| Error::new(format!("reading {}: {error}", program.display())))?;
    Ok(vec![File {
        path: PROGRAM.to_owned(),
        mode: 0o755,
        content: Content::Bytes(bytes),
    }])
}

/// The client as two units, for an image whose pid 1 is `/sbin/init`: one holds an IPv4
/// lease for `eth0`, as [`hold_the_lease`] wants it held, one an IPv6 one, which most
/// networks have none of. Each is started again until there is an `eth0`.
pub(crate) fn units() -> Vec<File> {
    [
        ("dhcpc", "IPv4", "-i eth0 -t 5 -T 2"),
        ("dhcpc6", "IPv6", "-6 -i eth0"),
    ]
    .into_iter()
    .flat_map(|(name, family, options)| {
        crate::init::wanted_unit(
            &format!("{name}.service"),
            &format!(
                "# Written by cargo xtask.\n\
                     [Unit]\n\
                     Description=An {family} address for eth0\n\
                     StartLimitIntervalSec=0\n\
                     \n\
                     [Service]\n\
                     Type=exec\n\
                     ExecStart=/{PROGRAM} {options}\n\
                     Restart=always\n\
                     RestartSec=2s\n"
            ),
        )
    })
    .collect()
}

/// Refuse an image whose partitions description (`description`, `etc/ferrix/partitions`) grants a native service a
/// port and whose network start-up (`script`) runs its DHCP client with `-q`
/// (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.1, ledger 11596 P5): with `-q` the client
/// never renews and the Linux side keeps the address past the lease's end, while `netd`
/// follows the lease from the frames and withdraws it from the units.
///
/// # Errors
///
/// The line that runs the client with `-q`, when the description has a `net` link.
pub(crate) fn hold_the_lease(description: &File, script: &str) -> Result<()> {
    let Content::Bytes(bytes) = &description.content else {
        return Ok(());
    };
    let grants = ferrix_partition_desc::Description::parse(bytes).is_ok_and(|parsed| {
        parsed
            .links()
            .any(|link| link.kind() == ferrix_partition_desc::LINK_NET)
    });
    match quitting(grants, script) {
        Some(line) => Err(Error::new(format!(
            "this image's description grants a native service a port, and its network start-up \
             runs its DHCP client with -q, which never renews the lease netd follows \
             (NATIVE-SERVICES-NET.md §5.1): `{line}`"
        ))),
        None => Ok(()),
    }
}

/// The first line of `script` that runs `dhcpc` or `udhcpc` with `-q` (alone, among other
/// short options, or `--quit`), when `grants` a port; `None` otherwise.
fn quitting(grants: bool, script: &str) -> Option<&str> {
    if !grants {
        return None;
    }
    script.lines().find(|line| {
        line.split([';', '&', '|', '(', ')', '`'])
            .any(|command| client_quits(command.split_whitespace()))
    })
}

/// Words a command may start with before its program.
const SHELL_WORDS: [&str; 10] = [
    "if", "then", "else", "elif", "do", "while", "until", "!", "exec", "nohup",
];

/// Whether `words`, one command's, run the DHCP client with `-q`. The client's short options
/// are `udhcpc`'s: `i`, `t`, `T` and `A` take a value, the rest of their word or the next.
fn client_quits<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    let is_client = words
        .find(|word| !SHELL_WORDS.contains(word))
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|program| program == "dhcpc" || program == "udhcpc");
    if !is_client {
        return false;
    }
    let mut value_next = false;
    for word in words {
        if value_next {
            value_next = false;
            continue;
        }
        if word == "--quit" {
            return true;
        }
        let Some(letters) = word.strip_prefix('-').filter(|rest| !rest.starts_with('-')) else {
            continue;
        };
        for (at, letter) in letters.char_indices() {
            if letter == 'q' {
                return true;
            }
            if matches!(letter, 'i' | 't' | 'T' | 'A') {
                value_next = at + letter.len_utf8() == letters.len();
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::quitting;

    #[test]
    fn a_client_that_quits_is_refused_where_a_port_is_granted() {
        for script in [
            "ip link set eth0 up\ndhcpc -i eth0 -n -q -t 5 -T 2\n",
            "dhcpc -i eth0 -nq",
            "/bin/udhcpc -q -i eth0 &",
            "ip link set eth0 up; dhcpc --quit -i eth0",
            "if dhcpc -t 5 -q > /dev/null; then echo up; fi",
            "if lease=$(dhcpc -i eth0 -n -q -t 30 -T 2 2> /dev/null); then",
        ] {
            assert!(quitting(true, script).is_some(), "{script}");
            assert_eq!(quitting(false, script), None, "no port granted: {script}");
        }
    }

    #[test]
    fn a_client_that_holds_its_lease_is_taken() {
        for script in [
            "ip link set eth0 up\ndhcpc -i eth0 -t 5 -T 2 &\nsleep 5\n",
            "dhcpc -i q -t 5",
            "dhcpc -iq",
            "dhcpc -T q",
            "echo dhcpc -q",
            "grep -q dhcpc /etc/rc",
        ] {
            assert_eq!(quitting(true, script), None, "{script}");
        }
    }
}
