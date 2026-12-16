use rustls::{ClientConfig,ServerConfig,ClientConnection,ServerConnection,CertificateError,Error};
use rustls::pki_types::{CertificateDer,PrivatePkcs8KeyDer};
use rustls_platform_verifier::Verifier;
use std::io::{Read,Write};

fn tls_handshake(name:&'static str, extra:bool)->Result<(),Error>{
    let provider=Arc::new(rustls::crypto::ring::default_provider());
    let cert=CertificateDer::from(include_bytes!("leaf.der").to_vec());
    let ca=CertificateDer::from(include_bytes!("ca.der").to_vec());
    let key=PrivatePkcs8KeyDer::from(include_bytes!("leaf.key.der").to_vec());
    let verifier=Verifier::new_with_extra_roots(extra.then_some(ca),provider.clone())?;
    let client=ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth();
    let server=ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth().with_single_cert(vec![cert],key.into())?;
    let mut c=ClientConnection::new(Arc::new(client),name.try_into().unwrap())?;
    let mut s=ServerConnection::new(Arc::new(server))?;
    for _ in 0..10 {
        let mut wire=Vec::new();
        c.write_tls(&mut wire).unwrap();
        s.read_tls(&mut &wire[..]).unwrap();
        s.process_new_packets()?;
        wire.clear();
        s.write_tls(&mut wire).unwrap();
        c.read_tls(&mut &wire[..]).unwrap();
        c.process_new_packets()?;
        if !c.is_handshaking() && !s.is_handshaking(){break;}
    }
    assert!(!c.is_handshaking() && !s.is_handshaking());
    let mut msg=[0u8;32];
    getrandom::fill(&mut msg).unwrap();
    c.writer().write_all(&msg).unwrap();
    let mut wire=Vec::new();
    c.write_tls(&mut wire).unwrap();
    assert!(!wire.windows(msg.len()).any(|w|w==msg));
    s.read_tls(&mut &wire[..]).unwrap();
    s.process_new_packets()?;
    let mut echo=[0u8;32];
    s.reader().read_exact(&mut echo).unwrap();
    assert_eq!(echo,msg);
    Ok(())
}
fn exercise_tls(){
    tls_handshake("local.invalid",true).unwrap();
    assert!(matches!(tls_handshake("wrong.invalid",true),Err(Error::InvalidCertificate(
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext{..}))));
    assert!(matches!(tls_handshake("local.invalid",false),Err(Error::InvalidCertificate(
        CertificateError::UnknownIssuer))));
}
