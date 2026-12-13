//! BIOS enrollment. The pinned boot leaf can authenticate only itself.
//! It is never a trust anchor for a viewer.
use super::{Result, wire};
use lode_net::tls;
use rustls::{
    DigitallySignedStruct, DistinguishedName, Error, ServerConfig, SignatureScheme,
    client::danger::HandshakeSignatureValid,
    pki_types::{CertificateDer, UnixTime},
    server::{
        WebPkiClientVerifier,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
};
use std::sync::Arc;

#[derive(Debug)]
struct Roles {
    issued: bool,
    boot: CertificateDer<'static>,
    viewer: String,
    device: Arc<dyn ClientCertVerifier>,
    readers: Arc<dyn ClientCertVerifier>,
}
impl ClientCertVerifier for Roles {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        end: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, Error> {
        if *end == self.boot && chain.is_empty() {
            // Automatic leaves are reconstructed from an issuer-verified
            // lease. TLS CertificateVerify still proves possession.
            if self.issued {
                return Ok(ClientCertVerified::assertion());
            }
            return self.device.verify_client_cert(end, chain, now);
        }
        if tls::fingerprint(end.as_ref()) == self.viewer {
            return self.readers.verify_client_cert(end, chain, now);
        }
        Err(Error::General("unknown live role".into()))
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 required".into()))
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        self.readers.verify_tls13_signature(m, c, s)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.readers.supported_verify_schemes()
    }
}
pub(super) fn server(
    ca: &str,
    cert: &str,
    key: &str,
    file: &str,
    viewer: &str,
) -> Result<(Arc<ServerConfig>, String)> {
    let text = std::fs::read_to_string(file)?;
    let hex = text.trim();
    if !(320..=900).contains(&hex.len())
        || !hex.len().is_multiple_of(2)
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("expected one trusted lode-pin hex value".into());
    }
    let boot = CertificateDer::from(
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<std::result::Result<Vec<_>, _>>()?,
    );
    pinned(ca, cert, key, boot, viewer, false)
}
pub(super) fn pinned(
    ca: &str,
    cert: &str,
    key: &str,
    boot: CertificateDer<'static>,
    viewer: &str,
    issued: bool,
) -> Result<(Arc<ServerConfig>, String)> {
    let pin = tls::fingerprint(boot.as_ref());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(boot.clone())?;
    let crypto = Arc::new(lode_net::provider::provider());
    let verifier = Roles {
        issued,
        boot,
        viewer: wire::pin(viewer)?,
        device: WebPkiClientVerifier::builder_with_provider(Arc::new(roots), crypto.clone())
            .build()?,
        readers: WebPkiClientVerifier::builder_with_provider(
            Arc::new(tls::roots(ca.as_ref())?),
            crypto.clone(),
        )
        .build()?,
    };
    let config = ServerConfig::builder_with_provider(crypto)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(
            tls::certificates(cert.as_ref())?,
            tls::private_key(key.as_ref())?,
        )?;
    Ok((Arc::new(config), pin))
}
