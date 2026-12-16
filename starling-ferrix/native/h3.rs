use bytes::Buf;
use std::sync::Arc;
use rustls::pki_types::{CertificateDer,pem::PemObject};
#[tokio::main(flavor="current_thread")]
async fn main() {
    let mut roots=rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file("private/chain.pem").unwrap()).unwrap();
    let mut tls=rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13]).unwrap()
        .with_root_certificates(roots).with_no_client_auth();
    tls.alpn_protocols=vec![b"h3".to_vec()];
    let mut ep=quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    ep.set_default_client_config(quinn::ClientConfig::new(Arc::new(quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap())));
    let c=ep.connect("127.0.0.1:39453".parse().unwrap(),"live.ferrix-os.org").unwrap().await.unwrap();
    let (mut driver,mut http)=h3::client::new(h3_quinn::Connection::new(c)).await.unwrap();
    let handle=tokio::spawn(async move {std::future::poll_fn(|cx|driver.poll_close(cx)).await});
    let mut req=http.send_request(http::Request::get("https://live.ferrix-os.org/health.txt").body(()).unwrap()).await.unwrap();
    req.finish().await.unwrap();
    assert_eq!(req.recv_response().await.unwrap().status(),200);
    let mut body=Vec::new();
    while let Some(mut buf)=req.recv_data().await.unwrap(){body.extend_from_slice(&buf.copy_to_bytes(buf.remaining()));}
    assert_eq!(String::from_utf8(body).unwrap().trim(),"Ferrgate on Ferrix");
    println!("HTTP/3 health over QUIC OK");
    handle.abort();
}
