// Private in-guest smoke test only. Trust exactly the freshly generated
// certificate on this volume and require a verified localhost handshake.
fn probe(tcp:std::net::TcpStream,mark:&impl Fn(u8))->std::io::Result<()>{
    use std::{io::{Read,Write},sync::Arc,time::Duration};
    use rustls::pki_types::{CertificateDer,pem::PemObject};
    let err=|_|std::io::Error::other("invalid lab certificate");
    let pem=std::fs::read("starling-data/cert.pem")?;
    let cert=CertificateDer::from_pem_slice(&pem).map_err(err)?;
    let mut roots=rustls::RootCertStore::empty();
    roots.add(cert).map_err(std::io::Error::other)?;
    mark(201);
    let cfg=rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions().map_err(std::io::Error::other)?
        .with_root_certificates(roots).with_no_client_auth();
    let conn=rustls::ClientConnection::new(Arc::new(cfg),"localhost".try_into().unwrap()).map_err(std::io::Error::other)?;
    tcp.set_read_timeout(Some(Duration::from_secs(8)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(8)))?;
    let mut tls=rustls::StreamOwned::new(conn,tcp);
    while tls.conn.is_handshaking(){tls.conn.complete_io(&mut tls.sock)?;}
    mark(202);
    for (id,body) in [(0u16,&[8,0x80,0x88,4][..]),(2,&b"\x0a\x07fxprobe\x28\x01"[..])]{
        tls.write_all(&id.to_be_bytes())?;
        tls.write_all(&(body.len() as u32).to_be_bytes())?;
        tls.write_all(body)?;
    }
    tls.flush()?;
    mark(203);
    let mut got=[false;4];
    for _ in 0..96{
        let mut h=[0;6];tls.read_exact(&mut h)?;
        let len=u32::from_be_bytes(h[2..].try_into().unwrap());
        if len>1024*1024{return Err(std::io::Error::other("oversize"))}
        let mut body=vec![0;len as usize];tls.read_exact(&mut body)?;
        let kind=u16::from_be_bytes([h[0],h[1]]);
        match kind{
            0=>got[0]=true,
            4=>{mark(204);if body.first()==Some(&8){mark(210+body[1].min(20))}unsafe{fx_console(body.as_ptr(),body.len())};return Err(std::io::Error::other("server rejected login"))}
            7=>got[1]=true,
            9=>got[2]=true,
            15=>got[3]=body.len()>=54,
            5=>{mark(205);if !body.is_empty()&&got.iter().all(|x|*x){mark(206);return Ok(())}break},
            _=>{}
        }
    }
    Err(std::io::Error::other("incomplete server sync"))
}
