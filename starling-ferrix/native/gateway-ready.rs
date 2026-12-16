fn check_gateway(tcp:std::net::TcpStream)->std::io::Result<()>{
    use std::{io::{Read,Write},sync::Arc,time::Duration};
    use rustls::pki_types::{CertificateDer,pem::PemObject};
    let err=|_|std::io::Error::other("invalid server certificate");
    let pem=std::fs::read("starling-data/cert.pem")?;
    let cert=CertificateDer::from_pem_slice(&pem).map_err(err)?;
    let mut roots=rustls::RootCertStore::empty();
    roots.add(cert).map_err(std::io::Error::other)?;

    let cfg=rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions().map_err(std::io::Error::other)?
        .with_root_certificates(roots).with_no_client_auth();
    let conn=rustls::ClientConnection::new(Arc::new(cfg),"localhost".try_into().unwrap()).map_err(std::io::Error::other)?;
    tcp.set_read_timeout(Some(Duration::from_secs(8)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(8)))?;
    let mut tls=rustls::StreamOwned::new(conn,tcp);
    while tls.conn.is_handshaking(){tls.conn.complete_io(&mut tls.sock)?;}

    for (id,body) in [(0u16,&[8,0x80,0x88,4][..]),(2,&b"\x0a\x07fxprobe\x28\x01"[..])]{
        tls.write_all(&id.to_be_bytes())?;
        tls.write_all(&(body.len() as u32).to_be_bytes())?;
        tls.write_all(body)?;
    }
    tls.flush()?;

    let mut got=[false;4];
    for _ in 0..96{
        let mut h=[0;6];tls.read_exact(&mut h)?;
        let len=u32::from_be_bytes(h[2..].try_into().unwrap());
        if len>1024*1024{return Err(std::io::Error::other("oversize"))}
        let mut body=vec![0;len as usize];tls.read_exact(&mut body)?;
        let kind=u16::from_be_bytes([h[0],h[1]]);
        match kind{
            0=>got[0]=true,
            4=>return Err(std::io::Error::other("server rejected login")),
            7=>got[1]=true,
            9=>got[2]=true,
            15=>got[3]=body.len()>=54,
            5=>{if !body.is_empty()&&got.iter().all(|x|*x){return Ok(())}break},
            _=>{}
        }
    }
    Err(std::io::Error::other("incomplete server sync"))
}
