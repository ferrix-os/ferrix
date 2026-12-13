//! One protected directory per appliance. Only the issuer writes the lease.
use super::*;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::{
    fs,
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
};
use zeroize::Zeroizing;
#[path = "../../boot_profile.rs"]
mod profile;

fn now() -> Result<u64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs())
}
fn fresh() -> Result<[u8; 32]> {
    let mut b = [0; 32];
    lode_net::random::fill(&mut b)?;
    Ok(b)
}
fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
pub(super) fn provision(dir: &Path, device: bool) -> Result<()> {
    let mut raw = Zeroizing::new([0u8; 512]);
    if device {
        raw[..8].copy_from_slice(b"FXLODE01");
        let key = SigningKey::from_bytes(&fresh()?);
        raw[8..40].copy_from_slice(key.as_bytes());
        raw[40..72].copy_from_slice(key.verifying_key().as_bytes());
        create(&dir.join("identity.raw"), raw.as_ref())?;
        create(&dir.join("device.pub"), &raw[40..72])
    } else {
        let mut public = b"FXLODEP1".to_vec();
        for part in raw[..64].as_chunks_mut::<32>().0 {
            let key = SigningKey::from_bytes(&fresh()?);
            part.copy_from_slice(key.as_bytes());
            public.extend(key.verifying_key().to_bytes());
        }
        create(&dir.join("issuer.key"), &raw[..64])?;
        create(&dir.join("issuer.pub"), &public)
    }
}
fn registered(dir: &Path) -> Result<VerifyingKey> {
    let bytes = fs::read(dir.join("device.pub")).map_err(|_| "revoked or missing device")?;
    Ok(VerifyingKey::from_bytes(bytes.as_slice().try_into()?).map_err(|_| "device key")?)
}
pub(super) fn run(dir: &Path) -> Result<()> {
    let file = fs::File::open(dir.join("issuer.key"))?;
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        return Err("issuer key must be private".into());
    }
    let mut raw = Zeroizing::new([0; 64]);
    (&file).read_exact(raw.as_mut())?;
    let time = SigningKey::from_bytes(raw[..32].try_into()?);
    let ca = SigningKey::from_bytes(raw[32..].try_into()?);
    drop(raw);
    // A protected, issuer-owned directory and singleton lock allow a
    // restart after an unclean shutdown without displacing another issuer.
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let lock = fs::File::open(dir)?;
    lock.try_lock()?;
    let path = dir.join("issuer.sock");
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_socket() || meta.uid() != file.metadata()?.uid() {
            return Err("unexpected socket owner or type".into());
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    for stream in listener.incoming() {
        if let Err(e) = stream
            .map_err(Into::into)
            .and_then(|s| issue(dir, s, &time, &ca))
        {
            eprintln!("enrollment rejected: {e}");
        }
    }
    Ok(())
}

fn issue(dir: &Path, mut socket: UnixStream, time: &SigningKey, ca: &SigningKey) -> Result<()> {
    let device = registered(dir)?;
    let start = Instant::now();
    socket.set_read_timeout(Some(sec(10)))?;
    socket.set_write_timeout(Some(sec(2)))?;
    let mut msg = [0u8; 144];
    msg[..8].copy_from_slice(b"FX-TIME1");
    socket.read_exact(&mut msg[8..40])?;
    let issued = now()?;
    msg[40..48].copy_from_slice(&issued.to_be_bytes());
    msg[48..80].copy_from_slice(&fresh()?);
    socket.write_all(&msg[40..80])?;
    socket.write_all(&time.sign(&msg[..80]).to_bytes())?;
    // TLS exporter, requested public key and two independent signatures.
    let mut response = [0; 192];
    socket.read_exact(&mut response)?;
    msg[80..].copy_from_slice(&response[..64]);
    msg[..8].copy_from_slice(b"FXPROOF1");
    device
        .verify_strict(&msg, &Signature::from_bytes(response[64..128].try_into()?))
        .map_err(|_| "invalid proof")?;
    let pk = VerifyingKey::from_bytes(msg[112..].try_into()?).map_err(|_| "invalid public key")?;
    msg[..8].copy_from_slice(b"FX-LEAF1");
    pk.verify_strict(&msg, &Signature::from_bytes(response[128..].try_into()?))
        .map_err(|_| "invalid proof")?;
    if start.elapsed() >= sec(30) || registered(dir)? != device {
        return Err("expired or revoked".into());
    }
    let body = profile::tbs(pk.as_bytes(), issued, true).ok_or("time")?;
    let signature = ca.sign(&body).to_bytes();
    // Keep the previous pin usable until the requester has received
    // and verified its certificate. No cutover on a lost reply.
    socket.write_all(&signature)?;
    let mut ack = [0; 64];
    socket.read_exact(&mut ack)?;
    let mut receipt = b"FX-RECV1".to_vec();
    receipt.extend(signature);
    pk.verify_strict(&receipt, &Signature::from_bytes(&ack))
        .map_err(|_| "bad receipt")?;
    if start.elapsed() >= sec(30) || registered(dir)? != device {
        return Err("expired or revoked".into());
    }
    let mut lease = device.to_bytes().to_vec();
    lease.extend(issued.to_be_bytes());
    lease.extend(pk.to_bytes());
    lease.extend(signature);
    lease.extend(ca.sign(&lease).to_bytes());
    let tmp = dir.join(format!("pending-{issued}-{}", std::process::id()));
    create(&tmp, &lease)?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o640))?;
    fs::rename(tmp, dir.join("current"))?;
    eprintln!("issued BIOS web identity at {issued}");
    socket.write_all(&[1])?;
    Ok(())
}
pub(super) fn current(dir: &Path) -> Result<Vec<u8>> {
    let lease = fs::read(dir.join("current"))?;
    if lease.len() != 200 || &lease[..32] != registered(dir)?.as_bytes() {
        return Err("revoked".into());
    }
    let issued = u64::from_be_bytes(lease[32..40].try_into()?);
    if !matches!(now()?.checked_sub(issued), Some(0..86400)) {
        return Err("expired".into());
    }
    let body = profile::tbs(lease[40..72].try_into()?, issued, true).ok_or("time")?;
    let public = fs::read(dir.join("issuer.pub"))?;
    let ca = VerifyingKey::from_bytes(
        public
            .strip_prefix(b"FXLODEP1")
            .and_then(|v| v.get(32..))
            .ok_or("issuer")?
            .try_into()?,
    )
    .map_err(|_| "invalid public key")?;
    ca.verify_strict(
        &lease[..136],
        &Signature::from_bytes(lease[136..].try_into()?),
    )
    .map_err(|_| "bad device binding")?;
    ca.verify_strict(&body, &Signature::from_bytes(lease[72..136].try_into()?))
        .map_err(|_| "invalid proof")?;
    Ok(profile::certificate(&body, lease[72..136].try_into()?))
}

pub(super) fn config(cert: &str, key: &str) -> Result<Arc<rustls::ServerConfig>> {
    use lode_net::tls;
    let mut c =
        rustls::ServerConfig::builder_with_provider(Arc::new(lode_net::provider::provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                tls::certificates(cert.as_ref())?,
                tls::private_key(key.as_ref())?,
            )?;
    c.alpn_protocols = vec![b"lode-enroll/1".to_vec()];
    c.send_tls13_tickets = 0;
    c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    Ok(Arc::new(c))
}
pub(super) fn enroll(
    dir: &Path,
    mut sock: std::net::TcpStream,
    cfg: Arc<rustls::ServerConfig>,
) -> Result<()> {
    sock.set_write_timeout(Some(sec(3)))?;
    let start = Instant::now();
    let mut request = [0; 40];
    sock.read_exact(&mut request)?;
    if &request[..8] != b"FX-TIME1" || start.elapsed() > sec(4) {
        return Err("bad request".into());
    }
    let mut issuer = UnixStream::connect(dir.join("issuer.sock"))?;
    issuer.set_read_timeout(Some(sec(5)))?;
    issuer.set_write_timeout(Some(sec(2)))?;
    issuer.write_all(&request[8..])?;
    let mut stamp = [0; 104];
    issuer.read_exact(&mut stamp)?;
    sock.write_all(&stamp)?;
    let mut conn = rustls::ServerConnection::new(cfg)?;
    while conn.is_handshaking() {
        let _ = conn.complete_io(&mut sock)?;
        if start.elapsed() >= sec(8) {
            return Err("slow enrollment".into());
        }
    }
    if conn.alpn_protocol() != Some(b"lode-enroll/1") {
        return Err("ALPN".into());
    }
    let binding = conn.export_keying_material([0; 32], b"EXPORTER-Ferrix-Lode-v1", None)?;
    let mut tls = rustls::Stream::new(&mut conn, &mut sock);
    tls.write_all(&binding)?;
    tls.flush()?;
    let mut proof = [0; 160];
    tls.read_exact(&mut proof)?;
    if start.elapsed() >= sec(15) {
        return Err("late proof".into());
    }
    issuer.write_all(&binding)?;
    issuer.write_all(&proof)?;
    let mut signature = [0; 64];
    issuer.read_exact(&mut signature)?;
    tls.write_all(&signature)?;
    tls.flush()?;
    let mut ack = [0; 64];
    tls.read_exact(&mut ack)?;
    issuer.write_all(&ack)?;
    let mut committed = [0];
    issuer.read_exact(&mut committed)?;
    tls.write_all(&committed)?;
    tls.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct State(std::path::PathBuf);
    impl Drop for State {
        fn drop(&mut self) {
            for file in ["issuer.pub", "device.pub", "current", "original"] {
                let _ = fs::remove_file(self.0.join(file));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn enrollment_requires_fresh_proof_and_delivery() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("lode-{}-{}", std::process::id(), now()?));
        fs::create_dir(&dir)?;
        let _cleanup = State(dir.clone());
        let device = SigningKey::from_bytes(&fresh()?);
        let ca = SigningKey::from_bytes(&fresh()?);
        let time = SigningKey::from_bytes(&fresh()?);
        let leaf = SigningKey::from_bytes(&fresh()?);
        let mut keys = b"FXLODEP1".to_vec();
        keys.extend(time.verifying_key().to_bytes());
        keys.extend(ca.verifying_key().to_bytes());
        create(&dir.join("issuer.pub"), &keys)?;
        create(&dir.join("device.pub"), device.verifying_key().as_bytes())?;
        let mut proof = [0; 192];
        let nonce = fresh()?;
        // Deliver once, replay against a new challenge, drop the receipt,
        // then try a bad device signature and a bad transport signature.
        for stage in 0..5 {
            let (mut client, server) = UnixStream::pair()?;
            client.set_read_timeout(Some(sec(2)))?;
            std::thread::scope(|scope| -> Result<()> {
                let task = scope.spawn(|| issue(&dir, server, &time, &ca).is_ok());
                client.write_all(&nonce)?;
                let mut stamp = [0; 104];
                client.read_exact(&mut stamp)?;
                let mut msg = b"FX-TIME1".to_vec();
                msg.extend(nonce);
                msg.extend(&stamp[..40]);
                time.verifying_key()
                    .verify_strict(&msg, &Signature::from_bytes(stamp[40..].try_into()?))
                    .map_err(|_| "stamp")?;
                if stage != 1 {
                    msg[..8].copy_from_slice(b"FXPROOF1");
                    msg.extend(fresh()?);
                    msg.extend(leaf.verifying_key().to_bytes());
                    proof[..64].copy_from_slice(&msg[80..]);
                    proof[64..128].copy_from_slice(&device.sign(&msg).to_bytes());
                    msg[..8].copy_from_slice(b"FX-LEAF1");
                    proof[128..].copy_from_slice(&leaf.sign(&msg).to_bytes());
                }
                match stage {
                    3 => proof[64] ^= 1,
                    4 => proof[128] ^= 1,
                    _ => {}
                }
                client.write_all(&proof)?;
                if stage == 0 {
                    let mut signature = [0; 64];
                    client.read_exact(&mut signature)?;
                    let mut receipt = b"FX-RECV1".to_vec();
                    receipt.extend(signature);
                    client.write_all(&leaf.sign(&receipt).to_bytes())?;
                    let mut committed = [0];
                    client.read_exact(&mut committed)?;
                    assert_eq!(committed, [1]);
                } else if stage == 2 {
                    let mut signature = [0; 64];
                    client.read_exact(&mut signature)?;
                    client.shutdown(std::net::Shutdown::Both)?;
                }
                assert_eq!(task.join().map_err(|_| "issuer")?, stage == 0);
                Ok(())
            })?;
            let cert = current(&dir)?;
            if stage == 0 {
                create(&dir.join("original"), &cert)?;
            }
            assert_eq!(cert, fs::read(dir.join("original"))?);
        }
        let mut bad = fs::read(dir.join("current"))?;
        bad[45] ^= 1;
        fs::write(dir.join("current"), bad)?;
        assert!(current(&dir).is_err());
        // Valid signatures alone must not permit time travel or an
        // expired transport key, even if a stale registry is restored.
        for issued in [now()? - 86400, now()? + 600] {
            let pk = leaf.verifying_key().to_bytes();
            let body = profile::tbs(&pk, issued, true).ok_or("time")?;
            let mut lease = device.verifying_key().to_bytes().to_vec();
            lease.extend(issued.to_be_bytes());
            lease.extend(pk);
            lease.extend(ca.sign(&body).to_bytes());
            lease.extend(ca.sign(&lease).to_bytes());
            fs::write(dir.join("current"), lease)?;
            assert!(current(&dir).is_err());
        }
        Ok(())
    }
}
