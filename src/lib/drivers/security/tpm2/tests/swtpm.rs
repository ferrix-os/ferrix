//! The operations against a TPM: `swtpm` (libtpms, the TPM 2.0 reference
//! code), started fresh for the test with a state directory of its own, over
//! its Unix socket. A host without `swtpm` on its path runs nothing here and
//! the test passes empty: the gate host has it (`TPM-SEALED-KEYS.md` §9),
//! GitHub's runners do not.

// The library's own dependency, which this test does not name.
use ferrix_sha256 as _;

// Only the live harness needs a Unix-domain socket. Portable TPM
// library tests run on every host.
#[cfg(not(unix))]
use ferrix_tpm2 as _;

#[cfg(unix)]
#[cfg(test)]
mod live {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use ferrix_tpm2::policy::{approval_digest, approved_policy, slot_policy_ref};
    use ferrix_tpm2::wire::Writer;
    use ferrix_tpm2::{
        Approval, COUNTER_INDEX, Error, KeyHierarchy, MAX_SEALED, PERMANENT_OWNER_AUTH_SET, Pcrs,
        Point, RH_OWNER, RS_PW, SEAL_PCRS, ST_SESSIONS, Signature, Step, Tpm, Transport,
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

    /// The NS-14 rows' test update key, and the other test key that signs to be
    /// refused (`tools/common/data/tpm-fixture`): never a release key.
    fn test_key(which: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../../tools/common/data/tpm-fixture")
            .join(format!("test-{which}-key.pem"))
    }

    /// `key`'s public point, as `openssl` gives it; `None` where `openssl` is
    /// not installed.
    fn point(key: &PathBuf) -> Option<Point> {
        let out = Command::new("openssl")
            .args(["pkey", "-pubout", "-outform", "DER", "-in"])
            .arg(key)
            .output()
            .ok()?;
        assert!(out.status.success(), "openssl pkey: {out:?}");
        let der = out.stdout;
        let tail = &der[der.len() - 65..];
        assert_eq!(tail[0], 4, "an uncompressed point");
        Some(Point {
            x: tail[1..33].try_into().unwrap(),
            y: tail[33..].try_into().unwrap(),
        })
    }

    /// An ASN.1 INTEGER of at most 33 bytes at `der`, left-padded to 32: the
    /// value and the bytes after it.
    fn integer(der: &[u8]) -> ([u8; 32], &[u8]) {
        assert_eq!(der[0], 2, "an INTEGER");
        let length = usize::from(der[1]);
        let value = &der[2..2 + length];
        let value = value.strip_prefix(&[0]).unwrap_or(value);
        let mut out = [0_u8; 32];
        out[32 - value.len()..].copy_from_slice(value);
        (out, &der[2 + length..])
    }

    /// `digest` signed by `key` with `openssl pkeyutl`, ECDSA over the digest as
    /// it is: the private key stays in openssl.
    fn sign(key: &PathBuf, digest: &[u8; 32], dir: &std::path::Path) -> Signature {
        let input = dir.join("digest.bin");
        std::fs::write(&input, digest).unwrap();
        let out = Command::new("openssl")
            .args(["pkeyutl", "-sign", "-inkey"])
            .arg(key)
            .arg("-in")
            .arg(&input)
            .output()
            .unwrap();
        assert!(out.status.success(), "openssl pkeyutl: {out:?}");
        let der = out.stdout;
        assert_eq!(der[0], 0x30, "a SEQUENCE");
        let (r, rest) = integer(&der[2..]);
        let (s, _) = integer(rest);
        Signature { r, s }
    }

    /// An approval of `pcr9` at `epoch` for `slot`, signed by `key`.
    fn approve(
        key: &PathBuf,
        slot: u8,
        epoch: u64,
        pcr9: &[u8; 32],
        dir: &std::path::Path,
    ) -> Approval {
        let approved = approved_policy(epoch, pcr9);
        let digest = approval_digest(&approved, &slot_policy_ref(slot).unwrap());
        Approval {
            slot,
            epoch,
            approved,
            key: point(key).unwrap(),
            signature: sign(key, &digest, dir),
        }
    }

    /// This TPM's PCR 9.
    fn pcr9<T: Transport>(tpm: &mut Tpm<T>) -> [u8; 32] {
        let mut value = [[0_u8; 32]; 1];
        assert_eq!(tpm.pcrs(Pcrs::of(&[9]), &mut value), Ok(1));
        value[0]
    }

    /// `TPM2_NV_UndefineSpace` of the epoch counter, by the owner: what Ferrix
    /// never sends, here only to show that it does not roll the epoch back.
    fn undefine_counter(socket: &mut Socket) {
        let mut command = [0_u8; 64];
        let mut writer = Writer::command(&mut command, ST_SESSIONS, 0x0122);
        writer.u32(RH_OWNER);
        writer.u32(COUNTER_INDEX);
        writer.u32(9);
        writer.u32(RS_PW);
        writer.sized(&[]);
        writer.u8(1);
        writer.sized(&[]);
        let length = writer.finish().unwrap();
        let mut response = [0_u8; 64];
        let got = socket.execute(&command[..length], &mut response).unwrap();
        assert_eq!(
            &response[6..10],
            &[0, 0, 0, 0],
            "NV_UndefineSpace: {:02x?}",
            &response[..got]
        );
    }

    /// The design's row on one TPM (`TPM-SEALED-KEYS.md` §14, ledger 11984
    /// D1, D3, D5): sealed under the update key; an approval of this boot's PCR 9
    /// at the counter's epoch unseals; after PCR 9 changes ("image B") the old
    /// approval is refused and a new one unseals; another key's, another slot's,
    /// a null-hierarchy ticket, an old epoch after one increment, a point not on
    /// the curve and a changed PCR 4 are each refused at their step, nothing
    /// deleted; an approval of the new epoch unseals.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one TPM's sequence of cases, each depending on the one before"
    )]
    fn a_seal_under_the_update_key_follows_approvals_and_the_epoch() {
        let Some((swtpm, stream)) = start("update") else {
            return;
        };
        let (key, other) = (test_key("update"), test_key("other"));
        let Some(public) = point(&key) else {
            return;
        };
        let dir = swtpm.dir.clone();
        let mut tpm = Tpm::new(Socket(stream));
        assert_eq!(tpm.counter(), Ok(None));
        let epoch = tpm.ensure_counter().unwrap();
        assert!(epoch >= 1);
        assert_eq!(tpm.ensure_counter(), Ok(epoch), "defined once");
        assert_eq!(tpm.counter(), Ok(Some(epoch)));

        let reference = slot_policy_ref(0).unwrap();
        let mut secret = [0_u8; 67];
        tpm.random(&mut secret).unwrap();
        tpm.seal_authorized(HANDLE, &secret, &public, &reference)
            .unwrap();
        assert_eq!(
            tpm.seal_authorized(HANDLE, &secret, &public, &reference),
            Err(Error::Occupied)
        );
        let mut out = [0_u8; MAX_SEALED];
        let a = approve(&key, 0, epoch, &pcr9(&mut tpm), &dir);
        let length = tpm
            .unseal_authorized(HANDLE, &a, &reference, &mut out)
            .unwrap();
        assert_eq!(&out[..length], &secret[..], "image A, its approval");

        // Image B: another PCR 9.
        let mut socket = tpm.into_transport();
        extend(&mut socket, 9, [0xBB; 32]);
        let mut tpm = Tpm::new(socket);
        let unseal = |tpm: &mut Tpm<Socket>, approval: &Approval, out: &mut [u8]| {
            tpm.unseal_authorized(HANDLE, approval, &reference, out)
        };
        assert_eq!(
            unseal(&mut tpm, &a, &mut out),
            Err(Error::Withheld(Step::Authorize)),
            "B with A's approval"
        );
        let b = approve(&key, 0, epoch, &pcr9(&mut tpm), &dir);
        assert_eq!(unseal(&mut tpm, &b, &mut out), Ok(secret.len()));
        assert_eq!(&out[..secret.len()], &secret[..], "B, its approval");

        let by_other = approve(&other, 0, epoch, &pcr9(&mut tpm), &dir);
        assert_eq!(
            unseal(&mut tpm, &by_other, &mut out),
            Err(Error::Withheld(Step::Unseal)),
            "B's approval signed by another key"
        );
        let other_slot = approve(&key, 1, epoch, &pcr9(&mut tpm), &dir);
        assert_eq!(
            unseal(&mut tpm, &other_slot, &mut out),
            Err(Error::Withheld(Step::Signature)),
            "another slot's approval"
        );
        assert_eq!(
            tpm.unseal_authorized_in(KeyHierarchy::Null, HANDLE, &b, &reference, &mut out),
            Err(Error::Withheld(Step::Authorize)),
            "the key in the null hierarchy: a null ticket (D3)"
        );
        let mut off_curve = b;
        off_curve.key.x = [0; 32];
        off_curve.key.y = [0; 32];
        // A point off the curve: refused when loaded, or at the latest when its
        // signature is checked.
        assert!(matches!(
            unseal(&mut tpm, &off_curve, &mut out),
            Err(Error::Withheld(Step::Key | Step::Signature))
        ));

        // The epoch raised once (D5): E refused, E+1 released.
        assert_eq!(tpm.increment_counter(), Ok(epoch + 1));
        assert_eq!(
            unseal(&mut tpm, &b, &mut out),
            Err(Error::Withheld(Step::Epoch)),
            "B's approval of the old epoch"
        );
        assert_eq!(tpm.present(HANDLE), Ok(true), "nothing deleted");
        let next = approve(&key, 0, epoch + 1, &pcr9(&mut tpm), &dir);
        assert_eq!(unseal(&mut tpm, &next, &mut out), Ok(secret.len()));
        assert_eq!(&out[..secret.len()], &secret[..], "B, approved for E+1");

        // Another loader (PCR 4): no approval opens it.
        let mut socket = tpm.into_transport();
        extend(&mut socket, 4, [0x44; 32]);
        let mut tpm = Tpm::new(socket);
        assert_eq!(
            unseal(&mut tpm, &next, &mut out),
            Err(Error::Withheld(Step::Unseal))
        );
        assert_eq!(tpm.present(HANDLE), Ok(true));
    }

    /// The counter's monotonic redefinition (ledger 11984 D2; TPM 2.0 Library
    /// Part 1, 37.2.6.3, "NV Counter Index"): undefined and defined again, its
    /// first increment gives more than it ever held.
    #[test]
    fn a_counter_undefined_and_defined_again_does_not_go_back() {
        let Some((_swtpm, stream)) = start("counter") else {
            return;
        };
        let mut tpm = Tpm::new(Socket(stream));
        let first = tpm.ensure_counter().unwrap();
        for _ in 0..4 {
            let _ = tpm.increment_counter().unwrap();
        }
        let held = tpm.counter().unwrap().unwrap();
        assert_eq!(held, first + 4);
        let mut socket = tpm.into_transport();
        undefine_counter(&mut socket);
        let mut tpm = Tpm::new(socket);
        assert_eq!(tpm.counter(), Ok(None));
        let again = tpm.ensure_counter().unwrap();
        assert!(again > held, "redefined at {again}, after {held}");
    }
}
