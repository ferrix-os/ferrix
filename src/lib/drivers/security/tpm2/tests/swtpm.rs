//! The operations against a TPM: `swtpm` (libtpms, the TPM 2.0 reference
//! code), started fresh for the test with a state directory of its own, over
//! its Unix socket. A host without `swtpm` on its path runs nothing here and
//! the test passes empty: the gate host has it (`TPM-SEALED-KEYS.md` §9),
//! GitHub's runners do not.

#[cfg(test)]
mod live {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use ferrix_tpm2::wire::Writer;
    use ferrix_tpm2::{
        Error, MAX_SEALED, PERMANENT_OWNER_AUTH_SET, Pcrs, RS_PW, SEAL_PCRS, ST_SESSIONS, Tpm,
        Transport,
    };

    /// A persistent handle of the owner's, for the test alone.
    const HANDLE: u32 = 0x8100_FF00;

    /// `swtpm`, running, and its directory: both gone when it drops.
    struct Swtpm {
        child: Child,
        dir: PathBuf,
    }

    impl Drop for Swtpm {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// `swtpm` started in a directory of its own, named by `which`, or `None`
    /// where it is not installed.
    fn start(which: &str) -> Option<(Swtpm, UnixStream)> {
        let dir =
            std::env::temp_dir().join(format!("ferrix-tpm2-test-{}-{which}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("state")).ok()?;
        let socket = dir.join("tpm.sock");
        let child = Command::new("swtpm")
            .args(["socket", "--tpm2", "--tpmstate"])
            .arg(format!("dir={}", dir.join("state").display()))
            .arg("--server")
            .arg(format!("type=unixio,path={}", socket.display()))
            .arg("--ctrl")
            .arg(format!(
                "type=unixio,path={}",
                dir.join("ctrl.sock").display()
            ))
            .args(["--flags", "not-need-init,startup-clear"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let running = Swtpm { child, dir };
        for _ in 0..100 {
            if let Ok(stream) = UnixStream::connect(&socket) {
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .ok()?;
                return Some((running, stream));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("swtpm started but its socket never answered");
    }

    /// Commands over `swtpm`'s socket: the command, then a response read by its
    /// header's size.
    #[derive(Debug)]
    struct Socket(UnixStream);

    impl Transport for Socket {
        fn execute(&mut self, command: &[u8], response: &mut [u8]) -> Result<usize, Error> {
            self.0.write_all(command).map_err(|_| Error::Transport)?;
            let header = response.get_mut(..10).ok_or(Error::Transport)?;
            self.0.read_exact(header).map_err(|_| Error::Transport)?;
            let mut size = [0_u8; 4];
            size.copy_from_slice(&header[2..6]);
            let size = usize::try_from(u32::from_be_bytes(size)).map_err(|_| Error::Transport)?;
            let rest = response.get_mut(10..size).ok_or(Error::Transport)?;
            self.0.read_exact(rest).map_err(|_| Error::Transport)?;
            Ok(size)
        }
    }

    /// `TPM2_PCR_Extend` of PCR `index` by one SHA-256 value: another boot's
    /// measurement, as far as a seal can tell.
    fn extend(socket: &mut Socket, index: u32, value: [u8; 32]) {
        let mut command = [0_u8; 128];
        let mut writer = Writer::command(&mut command, ST_SESSIONS, 0x0182);
        writer.u32(index);
        writer.u32(9);
        writer.u32(RS_PW);
        writer.sized(&[]);
        writer.u8(1);
        writer.sized(&[]);
        writer.u32(1);
        writer.u16(0x000B);
        writer.bytes(&value);
        let length = writer.finish().unwrap();
        let mut response = [0_u8; 64];
        let got = socket.execute(&command[..length], &mut response).unwrap();
        assert_eq!(
            &response[6..10],
            &[0, 0, 0, 0],
            "PCR_Extend: {:02x?}",
            &response[..got]
        );
    }

    #[test]
    fn a_secret_sealed_to_this_boots_pcrs_comes_back_until_one_changes() {
        let Some((_swtpm, stream)) = start("seal") else {
            return;
        };
        let mut tpm = Tpm::new(Socket(stream));
        assert_eq!(tpm.permanent().unwrap() & PERMANENT_OWNER_AUTH_SET, 0);
        let mut values = [[0_u8; 32]; 3];
        assert_eq!(tpm.pcrs(SEAL_PCRS, &mut values), Ok(3));

        let mut secret = [0_u8; 67];
        tpm.random(&mut secret).unwrap();
        assert!(secret.iter().any(|&byte| byte != 0));
        assert_eq!(tpm.present(HANDLE), Ok(false));
        tpm.seal(HANDLE, &secret, SEAL_PCRS).unwrap();
        assert_eq!(tpm.present(HANDLE), Ok(true));
        assert_eq!(tpm.seal(HANDLE, &secret, SEAL_PCRS), Err(Error::Occupied));

        let mut out = [0_u8; MAX_SEALED];
        let length = tpm.unseal(HANDLE, SEAL_PCRS, &mut out).unwrap();
        assert_eq!(&out[..length], &secret[..]);
        // Again: a start after a restart reads it the same way.
        assert_eq!(tpm.unseal(HANDLE, SEAL_PCRS, &mut out), Ok(secret.len()));

        // A PCR outside the policy changes nothing.
        let mut socket = tpm.into_transport();
        extend(&mut socket, 10, [0x55; 32]);
        let mut tpm = Tpm::new(socket);
        assert_eq!(tpm.unseal(HANDLE, SEAL_PCRS, &mut out), Ok(secret.len()));

        // Another kernel, as PCR 9 sees it: not released, and nothing deleted.
        let mut socket = tpm.into_transport();
        extend(&mut socket, 9, [0xAA; 32]);
        let mut tpm = Tpm::new(socket);
        assert_eq!(
            tpm.unseal(HANDLE, SEAL_PCRS, &mut out),
            Err(Error::NotReleased)
        );
        assert_eq!(tpm.present(HANDLE), Ok(true));

        tpm.evict(HANDLE).unwrap();
        assert_eq!(tpm.present(HANDLE), Ok(false));
        assert_eq!(tpm.unseal(HANDLE, SEAL_PCRS, &mut out), Err(Error::Absent));
        assert_eq!(tpm.evict(HANDLE), Err(Error::Absent));
    }

    #[test]
    fn only_the_owners_persistent_handles_and_bounded_secrets_are_taken() {
        let Some((_swtpm, stream)) = start("bounds") else {
            return;
        };
        let mut tpm = Tpm::new(Socket(stream));
        assert_eq!(tpm.present(0x8101_0001), Err(Error::Refused));
        assert_eq!(tpm.present(0x8100_0F00), Err(Error::Refused));
        assert_eq!(tpm.present(0x8000_0000), Err(Error::Refused));
        assert_eq!(tpm.present(0x8180_0000), Err(Error::Refused));
        assert_eq!(
            tpm.seal(HANDLE, &[0; MAX_SEALED + 1], SEAL_PCRS),
            Err(Error::TooLong)
        );
        assert_eq!(
            tpm.seal(HANDLE, &[1; 8], Pcrs::of(&[])),
            Err(Error::Refused)
        );
        assert_eq!(tpm.present(HANDLE), Ok(false));
    }
}
