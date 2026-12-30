//! What `build --disk-root` and `run` add to an image whose pid 1 is
//! `/sbin/init` when it is for a machine elsewhere, or asked for more than a
//! shell: the network and an SSH server as units (`--ssh-key`), accounts for
//! services (`--account`), the log (`--log`), and busybox's tools (`--tools`).
//!
//! An image given `--init` has all of these from pid 1's shell and its
//! `/etc/profile`, as root, and nothing starts one again that ends.

use crate::args::Args;
use crate::paths::Arch;
use crate::ports::{Content, File};
use crate::{Error, Result, auth, dhcp, init, initramfs, program_for, ssh, uutils};

/// Where the accounts are.
const PASSWD: &str = "etc/passwd";
/// Where the groups are.
const GROUP: &str = "etc/group";

/// `--account`'s `NAME=UID`: a system account's, so neither root's id nor a
/// person's, and a name `/etc/passwd` can hold.
///
/// # Errors
///
/// Anything else.
pub(crate) fn account(raw: &str) -> Result<(String, u32)> {
    let wrong = || {
        Error::new(format!(
            "--account wants NAME=UID, a name of a-z, 0-9 and - and an id from 1 to 999, not {raw}"
        ))
    };
    let (name, uid) = raw.split_once('=').ok_or_else(wrong)?;
    let uid: u32 = uid.parse().map_err(|_| wrong())?;
    let named = name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if named && (1..1000).contains(&uid) {
        Ok((name.to_owned(), uid))
    } else {
        Err(wrong())
    }
}

/// Add to `carried` what `args` asks for.
///
/// # Errors
///
/// `--ssh-key` without its server, an account there already, a busybox that
/// cannot be read, or a build that fails.
pub(crate) fn complete(arch: Arch, args: &Args, carried: &mut Vec<File>) -> Result<()> {
    let server = ssh::for_init(args, carried)?;
    if !server.is_empty() {
        carried.extend(server);
        carried.extend(dhcp::carried(arch)?);
        carried.extend(dhcp::units());
    }
    if !carried.iter().any(|file| file.path == PASSWD) {
        for (path, text) in [(PASSWD, auth::people()), (GROUP, auth::peoples_groups())] {
            carried.push(text_file(path, text));
        }
    }
    add_accounts(&args.accounts, carried)?;
    if args.log {
        carried.extend(crate::lode::kept());
    }
    if let Some(tools) = &args.tools {
        let program = program_for(tools, arch)?;
        let bytes = std::fs::read(&program)
            .map_err(|error| Error::new(format!("reading {}: {error}", program.display())))?;
        let more = initramfs::tools(&bytes, &uutils::carried(arch)?, carried);
        carried.extend(more);
    }
    Ok(())
}

/// A file of `text` for everybody to read.
fn text_file(path: &str, text: String) -> File {
    File {
        path: path.to_owned(),
        mode: 0o644,
        content: Content::Bytes(text.into_bytes()),
    }
}

/// Write `accounts` into the image's `/etc/passwd` and `/etc/group`.
fn add_accounts(accounts: &[(String, u32)], carried: &mut [File]) -> Result<()> {
    for (name, uid) in accounts {
        for (path, line) in [
            (
                PASSWD,
                format!(
                    "{name}:x:{uid}:{uid}:{name}:/var/lib/{name}:{}\n",
                    init::NOBODYS_SHELL
                ),
            ),
            (GROUP, format!("{name}:x:{uid}:\n")),
        ] {
            let Some(Content::Bytes(text)) = carried
                .iter_mut()
                .find(|file| file.path == path)
                .map(|file| &mut file.content)
            else {
                return Err(Error::new(format!("--account: the image has no {path}")));
            };
            let id = uid.to_string();
            let taken = String::from_utf8_lossy(text).lines().any(|line| {
                let mut fields = line.split(':');
                fields.next() == Some(name) || fields.nth(1) == Some(&id)
            });
            if taken {
                return Err(Error::new(format!(
                    "--account {name}={uid}: {path} has that name or id already"
                )));
            }
            text.extend_from_slice(line.as_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(files: &[File], path: &str) -> String {
        match &files.iter().find(|file| file.path == path).unwrap().content {
            Content::Bytes(bytes) => String::from_utf8(bytes.clone()).unwrap(),
            other => panic!("{path} is {other:?}"),
        }
    }

    #[test]
    fn an_account_is_a_name_and_a_system_id() {
        assert_eq!(account("starling=64").unwrap(), ("starling".to_owned(), 64));
        for wrong in [
            "starling", "=64", "root=0", "me=1000", "a:b=5", "A=5", "a=x", "-a=5",
        ] {
            assert!(account(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn accounts_are_added_once_and_log_in_nowhere() {
        let mut files = vec![
            text_file(PASSWD, auth::people()),
            text_file(GROUP, auth::peoples_groups()),
        ];
        add_accounts(&[("starling".to_owned(), 64)], &mut files).unwrap();
        let passwd = text(&files, PASSWD);
        assert!(passwd.starts_with("root:x:0:0:"));
        assert!(passwd.ends_with("\nstarling:x:64:64:starling:/var/lib/starling:/sbin/nologin\n"));
        assert!(text(&files, GROUP).ends_with("\nstarling:x:64:\n"));
        for taken in [("starling", 65), ("other", 64), ("ferrix", 7)] {
            assert!(add_accounts(&[(taken.0.to_owned(), taken.1)], &mut files).is_err());
        }
    }

    #[test]
    fn a_unit_is_there_and_wanted() {
        for name in ["dhcpc.service", "dhcpc6.service"] {
            let units = dhcp::units();
            let unit = text(&units, &format!("etc/ferrix/units/{name}"));
            assert!(unit.contains("\nRestart=always\n"));
            let wanted = format!("etc/ferrix/units/multi-user.target.wants/{name}");
            assert!(units.iter().any(|file| file.path == wanted
                && matches!(&file.content, Content::Link(to) if *to == format!("/etc/ferrix/units/{name}"))));
        }
    }
}
